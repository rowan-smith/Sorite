//! The comparison tab (NF-019): two sides of a file that version control
//! compares, side by side or in one column, in the editor area. The core
//! reads both sides and computes the diff; `model::diff` aligns the rows
//! and turns the chosen rows into the lines a provider action applies
//! (Git: stage or unstage these lines). Both columns are editor-view text
//! views (the text is the person's), scrolled together.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use ide_core::OpenRequest;
use ide_core::documents::DocumentId;
use ide_core::vcs::diff::{ComparisonState, ComparisonView, DiffSide};
use ide_editor_view::{Pos, Sel, View};
use ide_workbench::model::diff::{self as model, Colours, Column, DiffSource, Layout, Page, Row};
use ide_workbench::model::shell::TabKey;

use super::{Notice, SoriteApp};
use crate::labels::Labels;
use crate::present::DIFF_SLOT;
use crate::text_view;

/// Lines of context kept above a change the person moves to.
const SCROLL_CONTEXT: usize = 3;
/// How long typing in the working side pauses before the comparison is
/// read again.
const REREAD_PAUSE: Duration = Duration::from_millis(300);

/// What the comparison tabs keep in the app, by the core's comparison id.
#[derive(Default)]
pub(super) struct DiffTabs {
    pub pages: model::Pages,
    shown: HashMap<u64, Shown>,
    /// The last finished view of each comparison, shown while it is read
    /// again (after a change is staged, or while editing).
    ready: HashMap<u64, ComparisonView>,
    /// The sides each comparison was asked for.
    asked: HashMap<u64, (DiffSide, DiffSide)>,
    /// The document of the working side, while editing; `None` while it
    /// opens.
    docs: HashMap<u64, Option<DocumentId>>,
    /// The editor's revision the comparison last read, and when.
    seen: HashMap<u64, (u64, Instant)>,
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
    /// While editing: the editor's top line after the last frame.
    top_right: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct ShownKey {
    left: String,
    right: String,
    hunks: usize,
    layout: Layout,
    colours: [[u8; 4]; 4],
    one_column: bool,
    editing: bool,
}

/// What the header asks for.
enum Act {
    Layout(Layout),
    Switch(usize),
    Next(bool),
    Apply { action: String, partial: bool },
    Refresh,
    OpenFile,
    Edit(bool),
    Whitespace(bool),
}

fn tint(c: [u8; 4], alpha: u8) -> [u8; 4] {
    [c[0], c[1], c[2], alpha]
}

/// A comparison's colours, from the theme.
fn colours_of(ctx: &egui::Context, theme: &ide_core::theme::EditorTheme) -> Colours {
    let c = crate::style::colors(ctx);
    let green = crate::style::tokens(ctx)
        .palette
        .tone(ide_core::languages::IconTone::Green);
    Colours {
        removed: tint(theme.error.0, 0x38),
        added: tint(green.0, 0x38),
        empty: tint(c.muted.to_srgba_unmultiplied(), 0x14),
        number: theme.gutter_foreground.0,
    }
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

impl SoriteApp {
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
                self.diff_tabs.asked.insert(id, (c.left, c.right));
                self.shell.open(TabKey::Comparison(id));
            }
            Err(e) => self.notify(Notice::Warning(format!("Could not compare: {e}"))),
        }
    }

    /// Compare with Saved: the file on disk against the editor's text with
    /// the core's hunks; false when the core cannot (a file outside the
    /// open folders).
    pub(super) fn open_saved_comparison(&mut self, path: PathBuf) -> bool {
        self.open_core_comparison(
            path,
            DiffSide::Disk,
            DiffSide::Buffer,
            "saved",
            "Saved ↔ editor",
        )
    }

    /// Compare with Clipboard: the clipboard's text against the editor's
    /// (P4-023). Says why when the clipboard holds no text.
    pub(super) fn open_clipboard_comparison(&mut self, doc: DocumentId, clipboard: Option<String>) {
        let Some(path) = self.ide.document(doc).map(|d| d.path.clone()) else {
            return;
        };
        let Some(text) = clipboard.filter(|t| !t.is_empty()) else {
            self.notify(Notice::Info(
                "The clipboard holds no text to compare with".into(),
            ));
            return;
        };
        if !self.open_core_comparison(
            path,
            DiffSide::Clipboard(text.into()),
            DiffSide::Buffer,
            "clipboard",
            "Clipboard ↔ editor",
        ) {
            self.notify(Notice::Info(
                "Only files in an open folder can be compared with the clipboard".into(),
            ));
        }
    }

    /// Open the core's comparison of two sides of `path` in a comparison
    /// tab; false when the core refuses it.
    pub(super) fn open_core_comparison(
        &mut self,
        path: PathBuf,
        left: DiffSide,
        right: DiffSide,
        choice: &str,
        label: &str,
    ) -> bool {
        let Ok(id) = self.ide.vcs_compare(&path, left.clone(), right.clone()) else {
            return false;
        };
        let choice = model::Choice {
            id: choice.into(),
            label: label.into(),
            left: left.clone(),
            right: right.clone(),
        };
        let page = Page::new(path, vec![choice], 0, false);
        self.diff_tabs.pages.insert(id, page);
        self.diff_tabs.asked.insert(id, (left, right));
        self.shell.open(TabKey::Comparison(id));
        true
    }

    /// Show a comparison the core already opened (from history) in the
    /// active editor group.
    pub(super) fn show_fixed_comparison(&mut self, id: u64, page: Page) {
        self.diff_tabs.pages.insert(id, page);
        self.shell.open(TabKey::Comparison(id));
    }

    /// Show comparison `to` of the same file in place of `id`.
    fn switch_comparison(&mut self, id: u64, to: usize, auto: bool) {
        let Some(page) = self.diff_tabs.pages.get_mut(id) else {
            return;
        };
        page.chosen = to;
        page.auto = auto;
        page.notice = None;
        if !page.can_edit() {
            page.editing = false;
        }
        self.restart_comparison(id);
    }

    /// Ask the core again for comparison `id`'s page as it is now (its
    /// choice, and the editor's text while editing), in the same tab.
    fn restart_comparison(&mut self, id: u64) {
        let Some(page) = self.diff_tabs.pages.forget(id) else {
            return;
        };
        let tabs = &mut self.diff_tabs;
        let shown = tabs.shown.remove(&id);
        let ready = tabs.ready.remove(&id);
        let doc = tabs.docs.remove(&id);
        tabs.asked.remove(&id);
        tabs.seen.remove(&id);
        self.ide.vcs_close_comparison(id);
        let Some((left, right)) = page.sides() else {
            self.shell.groups.forget(&TabKey::Comparison(id));
            return;
        };
        let old_path = self.ide.vcs_file_offer(&page.path).and_then(|o| o.old_path);
        match self
            .ide
            .vcs_compare_named(&page.path, old_path, left.clone(), right.clone())
        {
            Ok(new) => {
                let tabs = &mut self.diff_tabs;
                // The same file and layout: keep the scroll position and
                // the last view until the new one is read.
                if let Some(s) = shown {
                    tabs.shown.insert(new, s);
                }
                if let Some(r) = ready {
                    tabs.ready.insert(new, r);
                }
                if page.editing
                    && let Some(d) = doc
                {
                    tabs.docs.insert(new, d);
                }
                tabs.asked.insert(new, (left, right));
                let ignore = page.ignore_whitespace;
                tabs.pages.insert(new, page);
                self.ide.vcs_set_comparison_whitespace(new, ignore);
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

    /// The document being edited in the active comparison tab, if any:
    /// editor commands (save, undo) apply to it.
    pub(super) fn comparison_document(&self) -> Option<DocumentId> {
        let id = self.shell.active_tab()?.comparison()?;
        self.diff_tabs
            .pages
            .get(id)
            .filter(|p| p.editing)
            .and(self.diff_tabs.docs.get(&id).copied().flatten())
    }

    /// A document opened in the background for a comparison's working
    /// side: the comparison takes it (no editor tab opens). Returns
    /// whether one did.
    pub(super) fn claim_for_comparison(&mut self, doc: DocumentId) -> bool {
        let Some(path) = self.ide.document(doc).map(|d| d.path.clone()) else {
            return false;
        };
        let mut claimed = false;
        for (id, d) in &mut self.diff_tabs.docs {
            if d.is_none()
                && self
                    .diff_tabs
                    .pages
                    .get(*id)
                    .is_some_and(|p| p.path == path)
            {
                *d = Some(doc);
                claimed = true;
            }
        }
        claimed
    }

    /// Stop editing in comparison `id`: a document with unsaved changes
    /// that no tab shows opens in a tab, so nothing is lost; else it
    /// closes.
    fn stop_editing(&mut self, id: u64) {
        let Some(Some(doc)) = self.diff_tabs.docs.remove(&id) else {
            return;
        };
        let elsewhere = self.shell.groups.is_open(&TabKey::Document(doc))
            || self.diff_tabs.docs.values().any(|d| *d == Some(doc));
        if elsewhere {
            return;
        }
        if self.ide.document(doc).is_some_and(|d| d.is_dirty()) {
            self.notify(Notice::Info(
                "The file has unsaved changes: it stays open in a tab".into(),
            ));
            self.shell.groups.add_behind(TabKey::Document(doc));
        } else {
            let _ = self.ide.close_document(doc, false);
            self.views.remove(&doc);
        }
    }

    /// Close the tab of comparison `id` in `group`; the core forgets the
    /// comparison when no group shows it.
    pub(super) fn close_comparison_tab(&mut self, group: usize, id: u64) {
        let still_open = self.shell.close_tab(group, TabKey::Comparison(id), None);
        if !still_open {
            self.stop_editing(id);
            let tabs = &mut self.diff_tabs;
            tabs.pages.forget(id);
            tabs.shown.remove(&id);
            tabs.ready.remove(&id);
            tabs.asked.remove(&id);
            tabs.seen.remove(&id);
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
        // While editing: the working side's document, opened in the
        // background (no tab opens for it).
        if page.editing && !self.diff_tabs.docs.contains_key(&id) {
            match self.ide.open_file_async(&page.path) {
                Ok(OpenRequest::Existing(doc)) => {
                    self.diff_tabs.docs.insert(id, Some(doc));
                }
                Ok(OpenRequest::Started) => {
                    self.diff_tabs.docs.insert(id, None);
                }
                Err(e) => {
                    if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                        p.editing = false;
                    }
                    self.notify(Notice::Warning(e.to_string()));
                }
            }
        }
        let doc = self.diff_tabs.docs.get(&id).copied().flatten();
        // The core is asked for what the page shows now (the editor's
        // text once it is open, while editing).
        let wanted = page.sides();
        if wanted.is_some()
            && self.diff_tabs.asked.get(&id) != wanted.as_ref()
            && (!page.editing || doc.is_some())
        {
            self.restart_comparison(id);
            ui.ctx().request_repaint();
            return;
        }
        // Typing in the working side: read again after a pause.
        if page.editing
            && let Some(rev) = doc
                .and_then(|d| self.ide.document(d))
                .map(|d| d.revision().0)
        {
            let now = Instant::now();
            let seen = *self.diff_tabs.seen.entry(id).or_insert((rev, now));
            if seen.0 != rev {
                if now.duration_since(seen.1) >= REREAD_PAUSE {
                    self.ide.vcs_reread_comparison(id);
                    self.diff_tabs.seen.insert(id, (rev, now));
                } else {
                    ui.ctx().request_repaint_after(REREAD_PAUSE);
                }
            }
        }
        let view = match &state {
            Some(ComparisonState::Ready(v)) => {
                self.diff_tabs.ready.insert(id, v.as_ref().clone());
                Some(v.as_ref().clone())
            }
            // Read again: the last view stays until the new one is in.
            Some(ComparisonState::Loading) => self.diff_tabs.ready.get(&id).cloned(),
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
                    if comparable && !page.editing {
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
                        let mut ignore = page.ignore_whitespace;
                        if ui
                            .checkbox(&mut ignore, "Ignore Whitespace")
                            .on_hover_text(
                                "Count lines that differ only in spaces and tabs as unchanged \
                                 (no stage or revert actions while on)",
                            )
                            .changed()
                        {
                            act = Some(Act::Whitespace(ignore));
                        }
                    }
                    if ui
                        .button("Refresh")
                        .on_hover_text("Read both sides again")
                        .clicked()
                    {
                        act = Some(Act::Refresh);
                    }
                    if page.can_edit() {
                        let (label, hover) = if page.editing {
                            ("Stop Editing", "Show the file on disk again")
                        } else {
                            (
                                "Edit",
                                "Change the working copy here, beside the other side",
                            )
                        };
                        if ui.button(label).on_hover_text(hover).clicked() {
                            act = Some(Act::Edit(!page.editing));
                        }
                    }
                    if ui.button("Open File").clicked() {
                        act = Some(Act::OpenFile);
                    }
                });
                if let Some(v) = &view {
                    ui.horizontal_wrapped(|ui| {
                        if page.editing {
                            return;
                        }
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
                        model::short_ids(&v.left.label),
                        model::short_ids(&v.right.label),
                        if same { " They are the same." } else { "" }
                    )];
                    lines.extend(model::notes(v));
                    if v.unsaved && !v.actions.is_empty() {
                        lines.push("Save the file to stage or unstage parts of it.".into());
                    }
                    if page.editing {
                        lines.push(
                            "Editing the working copy. Save, then stop editing to stage or unstage."
                                .into(),
                        );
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
            Some(ComparisonState::Loading) if view.is_none() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading both sides…");
                });
            }
            Some(ComparisonState::Failed(why)) => {
                ui.label(egui::RichText::new(why).color(c.error));
            }
            Some(ComparisonState::Ready(_) | ComparisonState::Loading) => {
                if let Some(v) = &view {
                    if page.editing && doc.is_none() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Opening the file…");
                        });
                    } else if let (true, Some(doc), Some(_)) = (page.editing, doc, &v.diff) {
                        self.comparison_editing(ui, id, pane, v, doc);
                    } else if v.diff.is_some() {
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
            Act::Whitespace(ignore) => {
                if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                    p.ignore_whitespace = ignore;
                }
                self.ide.vcs_set_comparison_whitespace(id, ignore);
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
            Act::Edit(on) => {
                if let Some(p) = self.diff_tabs.pages.get_mut(id) {
                    p.editing = on;
                }
                if !on {
                    self.stop_editing(id);
                }
            }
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
        let colours = colours_of(ui.ctx(), &theme);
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
            editing: false,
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
                    top_right: old_top,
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

    /// While editing: the other side on the left (its own lines, changed
    /// ones tinted) and the working copy in an editor on the right, with
    /// its change markers; scrolling either moves the other to the line
    /// beside it.
    fn comparison_editing(
        &mut self,
        ui: &mut egui::Ui,
        id: u64,
        pane: usize,
        v: &ComparisonView,
        doc: DocumentId,
    ) {
        let c = crate::style::colors(ui.ctx());
        let t = crate::style::tokens(ui.ctx());
        let theme = ide_workbench::model::tokens::editor_theme(self.ide.theme());
        let colours = colours_of(ui.ctx(), &theme);
        let diff = v.diff.as_ref().expect("checked by the caller");
        let key = ShownKey {
            left: v.left.token.clone(),
            right: v.right.token.clone(),
            hunks: diff.hunks.len(),
            layout: Layout::SideBySide,
            colours: [
                colours.removed,
                colours.added,
                colours.empty,
                colours.number,
            ],
            one_column: false,
            editing: true,
        };
        if self.diff_tabs.shown.get(&id).is_none_or(|s| s.key != key) {
            // Every line of the left side once, in order: row = line.
            let (rows, cut) = model::side_by_side(diff);
            let rows: Vec<Row> = rows.into_iter().filter(|r| r.left.is_some()).collect();
            let old = self.diff_tabs.shown.get(&id);
            let revision = old
                .and_then(|s| s.columns.first())
                .map_or(1, |(src, _)| ide_editor_view::Source::revision(src) + 1);
            let (top, top_right) = old.map_or((0, 0), |s| (s.top, s.top_right));
            let mut view = text_view::new_view();
            view.scroll_to_line(top);
            let source = DiffSource::new(v, &rows, Column::Left, colours, revision);
            let last = vec![view.selections().to_vec()];
            self.diff_tabs.shown.insert(
                id,
                Shown {
                    key,
                    rows,
                    cut,
                    columns: vec![(source, view)],
                    active: 0,
                    last,
                    top,
                    top_right,
                },
            );
        }
        let ppp = ui.ctx().pixels_per_point();
        let font_size = self.ide.settings().font_size;
        let rect = ui.available_rect_before_wrap();
        let gap = t.shape.border;
        let width = ((rect.width() - gap) / 2.0).max(0.0);
        let left = egui::Rect::from_min_size(rect.min, egui::vec2(width, rect.height()));
        let right = egui::Rect::from_min_max(egui::pos2(left.max.x + gap, rect.min.y), rect.max);
        ui.painter().vline(
            left.max.x + gap / 2.0,
            rect.y_range(),
            egui::Stroke::new(gap, c.border),
        );
        let name = Path::new(&v.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        {
            self.editor.prepare(ppp, font_size, &theme);
            let shown = self.diff_tabs.shown.get_mut(&id).expect("inserted above");
            let (src, view) = &mut shown.columns[0];
            let mut left_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(left)
                    .id_salt(("diff-column", pane, 0))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let line_text = |l: usize| src.line(l).to_owned();
            let mut follow = false;
            let _ = text_view::show(
                &mut left_ui,
                &mut self.editor,
                view,
                src,
                &line_text,
                &format!("Comparison left: {name}, {}", v.left.label),
                pane,
                &mut follow,
            );
        }
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right)
                .id_salt(("diff-editor", pane))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let out = crate::editor_host::show(
            &mut right_ui,
            &mut self.ide,
            doc,
            &mut self.editor,
            self.views.entry(doc).or_default(),
            DIFF_SLOT,
            font_size,
            None,
        );
        if let Some(n) = out.notice {
            self.notify(n);
        }
        // Scrolling one side moves the other to the line beside it.
        let hunks = &diff.hunks;
        let shown = self.diff_tabs.shown.get_mut(&id).expect("inserted above");
        let left_top = shown.columns[0].1.top_line();
        let state = self.views.entry(doc).or_default();
        let right_top = state.view(DIFF_SLOT).map_or(0, View::top_line);
        if right_top != shown.top_right {
            let to = model::map_line(hunks, right_top, true);
            shown.columns[0].1.scroll_to_line(to);
            shown.top = shown.columns[0].1.top_line();
            shown.top_right = right_top;
            ui.ctx().request_repaint();
        } else if left_top != shown.top {
            let to = model::map_line(hunks, left_top, false);
            if let Some(view) = state.view_mut(DIFF_SLOT) {
                view.scroll_to_line(to);
                shown.top_right = view.top_line();
            }
            shown.top = left_top;
            ui.ctx().request_repaint();
        }
    }
}
