//! History at the point of use (P4-032) in the native workbench: a
//! collapsible History section in the Version Control tool window for the
//! active file and the symbol at its caret, and Show History of Symbol at
//! Caret (editor context menu). The section asks the core only while it
//! is open; closed, nothing is read.

use std::time::SystemTime;

use eframe::egui;
use ide_core::history_context::{HistoryContextState, SymbolPart};
use ide_workbench::model::history_context::{RevisionRow, rows};

use super::SoriteApp;

/// What the person asked for in the section.
enum Ask {
    Refresh,
    OpenSymbol(u32, u32, String),
    OpenFile,
    OpenPath(std::path::PathBuf),
}

/// Section state kept between frames.
#[derive(Default)]
pub(crate) struct HistoryContextUi {
    /// Open Show History of Symbol at Caret once the context is ready.
    pub(crate) open_symbol: Option<ide_core::documents::DocumentId>,
    /// The caret seen last and since when: the context is asked for only
    /// once the caret rests ([`SETTLE`]), not on every line passed.
    caret: Option<(ide_core::documents::DocumentId, u32, std::time::Instant)>,
}

/// How long the caret rests before the section asks again.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

impl SoriteApp {
    fn caret_of(&self, doc: ide_core::documents::DocumentId) -> u32 {
        self.ide
            .document(doc)
            .map_or(0, |d| d.text.char_to_line(d.selection.head) as u32)
    }

    /// The History section of the Version Control tool window.
    pub(super) fn history_context_section(&mut self, ui: &mut egui::Ui) {
        let doc = self
            .active()
            .filter(|d| self.ide.document(*d).is_some_and(|d| !d.untitled));
        let mut ask = None;
        egui::CollapsingHeader::new("History of the current file")
            .id_salt("history-context")
            .default_open(false)
            .show(ui, |ui| {
                let Some(doc) = doc else {
                    ui.weak("Open a saved file to see its history.");
                    return;
                };
                let line = self.caret_of(doc);
                let now = std::time::Instant::now();
                let since = match self.history_context.caret {
                    Some((d, l, at)) if d == doc && l == line => at,
                    _ => {
                        self.history_context.caret = Some((doc, line, now));
                        now
                    }
                };
                // Open: computed for the file shown once the caret rests
                // (the core skips a request it already answered).
                let first = self.ide.history_context().is_none();
                if first || now.duration_since(since) >= SETTLE {
                    if let Err(e) = self.ide.request_history_context(doc, line) {
                        ui.weak(e);
                        return;
                    }
                } else {
                    ui.ctx().request_repaint_after(SETTLE);
                }
                let Some(view) = self.ide.history_context() else {
                    return;
                };
                let root = self.ide.workspace().map(|w| w.root().to_path_buf());
                let r = rows(view, root.as_deref(), SystemTime::now());
                let c = crate::style::colors(ui.ctx());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&r.heading);
                    if r.computing {
                        ui.spinner();
                    } else if ui
                        .small_button("Refresh")
                        .on_hover_text("Read the history again")
                        .clicked()
                    {
                        ask = Some(Ask::Refresh);
                    }
                    if ui.small_button("File History").clicked() {
                        ask = Some(Ask::OpenFile);
                    }
                });
                if let Some(p) = &r.problem {
                    ui.colored_label(c.warning, p);
                }
                if let Some(file) = &r.file {
                    ui.label(file);
                }
                if let Some(last) = &r.last {
                    revision(ui, last);
                }
                if let Some(s) = &r.symbol {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&s.title);
                        if let Some((start, end, name)) = &s.open
                            && ui
                                .small_button("Symbol History")
                                .on_hover_text("Every revision that changed these lines, in a tab")
                                .clicked()
                        {
                            ask = Some(Ask::OpenSymbol(*start, *end, name.clone()));
                        }
                    });
                    if let Some(note) = &s.note {
                        ui.weak(note);
                    } else {
                        ui.label(&s.summary);
                        ui.weak("Lines found from declarations (approximate)");
                    }
                    for row in &s.revisions {
                        revision(ui, row);
                    }
                    if s.more > 0 {
                        ui.weak(format!("{} more in Symbol History", s.more));
                    }
                }
                if !r.co_changes.is_empty() || r.co_change_note.is_some() {
                    ui.add_space(4.0);
                    ui.strong("Often changed with it");
                    for (path, count) in &r.co_changes {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(path).on_hover_text("Open").clicked() {
                                let full = root
                                    .as_deref()
                                    .map_or_else(|| path.into(), |r| r.join(path));
                                ask = Some(Ask::OpenPath(full));
                            }
                            ui.weak(count);
                        });
                    }
                    if let Some(note) = &r.co_change_note {
                        ui.weak(note);
                    }
                }
            });
        let Some(doc) = doc else { return };
        match ask {
            Some(Ask::Refresh) => {
                let line = self.caret_of(doc);
                if let Err(e) = self.ide.refresh_history_context(doc, line) {
                    self.notify(ide_core::Notice::Info(e));
                }
            }
            Some(Ask::OpenSymbol(start, end, name)) => {
                self.open_line_history(doc, start, end, &name)
            }
            Some(Ask::OpenFile) => {
                if let Some(path) = self.ide.document(doc).map(|d| d.path.clone()) {
                    let _ = self.open_history(&path, false);
                }
            }
            Some(Ask::OpenPath(path)) => self.open_file(&path),
            None => {}
        }
    }

    fn open_line_history(
        &mut self,
        doc: ide_core::documents::DocumentId,
        start: u32,
        end: u32,
        name: &str,
    ) {
        let Some(path) = self.ide.document(doc).map(|d| d.path.clone()) else {
            return;
        };
        match self.ide.vcs_open_line_history(&path, start, end, name) {
            Ok(id) => self
                .shell
                .open(ide_workbench::model::shell::TabKey::History(id)),
            Err(e) => self.notify(ide_core::Notice::Info(e)),
        }
    }

    /// Show History of Symbol at Caret.
    pub(super) fn show_symbol_history(&mut self) {
        let Some(doc) = self.active() else {
            self.notify(ide_core::Notice::Info("Open a file first".into()));
            return;
        };
        let line = self.caret_of(doc);
        if let Err(e) = self.ide.request_history_context(doc, line) {
            self.notify(ide_core::Notice::Info(e));
            return;
        }
        self.history_context.open_symbol = Some(doc);
        self.history_context_frame();
    }

    /// Every frame: finish a Show History of Symbol at Caret that waited
    /// for the context.
    pub(super) fn history_context_frame(&mut self) {
        let Some(doc) = self.history_context.open_symbol else {
            return;
        };
        let path = self.ide.document(doc).map(|d| d.path.clone());
        let Some(view) = self
            .ide
            .history_context()
            .filter(|v| Some(&v.path) == path.as_ref())
        else {
            self.history_context.open_symbol = None;
            return;
        };
        let outcome = match &view.state {
            HistoryContextState::Computing => return,
            HistoryContextState::Failed(e) => Err(e.clone()),
            HistoryContextState::Ready(c) => match &c.symbol {
                SymbolPart::Ready(s) => Ok((s.start, s.end, s.name.clone())),
                SymbolPart::NoSymbol => Err("No declaration encloses the caret".into()),
                SymbolPart::NotCommitted(n) => Err(format!("{n} is in no revision yet")),
                SymbolPart::Unsupported(why) | SymbolPart::Failed(why) => Err(why.clone()),
            },
        };
        self.history_context.open_symbol = None;
        match outcome {
            Ok((start, end, name)) => self.open_line_history(doc, start, end, &name),
            Err(e) => self.notify(ide_core::Notice::Info(e)),
        }
    }
}

fn revision(ui: &mut egui::Ui, row: &RevisionRow) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(ui.spacing().indent);
        ui.label(&row.text);
        ui.weak(&row.detail);
        for (label, url) in &row.reviews {
            if ui.link(label).on_hover_text(url).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    });
}
