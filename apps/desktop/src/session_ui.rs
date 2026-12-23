//! Workspace session restore in the native window (P4-010).
//!
//! When a folder opens, the core's saved session for it comes back as
//! restored tabs ([`ide_workbench::model::session`]): only the tab each
//! group shows is opened, the others when they are first shown, and
//! contributed tabs stay inert placeholders until then. The editor
//! arrangement is saved through the core (written off the owner thread)
//! about once a second when it changed, before another folder opens and
//! when the window closes.

use std::time::{Duration, Instant};

use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_core::text::{Selection, TextPosition};
use ide_core::workspace_session::EditorSession;
use ide_workbench::model::session::{self, EditorPositions};
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;

/// Restored folds wait at most this long for the syntax tree's folds;
/// then they are put back on what indentation and the server know.
const RESTORE_FOLDS_WITHIN: Duration = Duration::from_secs(2);

/// How often the arrangement is compared with the last one saved.
const SAVE_EVERY: Duration = Duration::from_secs(1);

/// The window's session bookkeeping.
#[derive(Debug, Default)]
pub(super) struct SessionSync {
    /// The arrangement last handed to the core.
    stored: Option<EditorSession>,
    checked: Option<Instant>,
    /// Restored files opened so far (for the warm-start measurement).
    pub opened: usize,
}

struct Positions<'a>(&'a SoriteApp);

impl EditorPositions for Positions<'_> {
    fn top_line(&self, doc: DocumentId) -> u32 {
        self.0
            .views
            .get(&doc)
            .and_then(|v| v.view(0))
            .map_or(0, |v| v.top_line() as u32)
    }

    fn folds(&self, doc: DocumentId) -> Vec<(u32, u32)> {
        self.0
            .views
            .get(&doc)
            .and_then(|v| v.view(0))
            .map(|v| {
                v.folds()
                    .iter()
                    .filter(|r| r.start > 0 && r.end > r.start)
                    .map(|r| (r.start as u32 - 1, r.end as u32 - 1))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl SoriteApp {
    /// The editor arrangement of the open folder now.
    pub(super) fn capture_session(&self) -> EditorSession {
        session::capture(
            &self.shell,
            &self.ide,
            &self.contributed_tabs,
            &Positions(self),
        )
    }

    /// Hand the arrangement to the core when it changed (`force`: now,
    /// else at most once per [`SAVE_EVERY`]).
    pub(super) fn save_session(&mut self, force: bool) {
        if self.ide.workspace().is_none() {
            return;
        }
        let now = Instant::now();
        if !force
            && self
                .session
                .checked
                .is_some_and(|t| now.duration_since(t) < SAVE_EVERY)
        {
            return;
        }
        self.session.checked = Some(now);
        let current = self.capture_session();
        if self.session.stored.as_ref() == Some(&current) {
            return;
        }
        self.ide.store_session(current.clone());
        self.session.stored = Some(current);
    }

    /// The folder just opened: put back its project choices and, when
    /// `editors` is set, its editor arrangement (lazily). Returns whether
    /// any tab was restored.
    pub(super) fn restore_folder_session(&mut self, editors: bool) -> bool {
        let restored = self.ide.restore_session();
        if let Some(notice) = restored.notice {
            self.notify(Notice::Warning(notice));
        }
        if !restored.changed_while_closed.is_empty() {
            let names: Vec<String> = restored
                .changed_while_closed
                .iter()
                .take(3)
                .map(|p| p.display().to_string())
                .collect();
            let more = restored.changed_while_closed.len().saturating_sub(3);
            self.notify(Notice::Info(format!(
                "Project files changed while Sorite was closed: {}{}. Their projects were read again.",
                names.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            )));
        }
        self.session.stored = None;
        if !editors {
            return false;
        }
        let arrangement = restored.editors;
        if !restored.missing.is_empty() {
            self.notify(Notice::Info(format!(
                "{} file(s) of the last session no longer exist and were not reopened.",
                restored.missing.len()
            )));
        }
        let left_out = session::restore(
            &mut self.shell,
            &self.ide,
            &mut self.contributed_tabs,
            &arrangement,
        );
        let held = self.shell.restored.held();
        if left_out > 0 || held > 0 {
            self.notify(Notice::Info(format!(
                "{} tab(s) of extensions that are off are not shown (at most {} placeholders are). \
                 They stay in this folder's saved arrangement and come back when the extension is on.",
                held.max(left_out),
                ide_workbench::model::contributed_tabs::MAX_INERT_UNAVAILABLE
            )));
        }
        let any = !arrangement.groups.is_empty();
        self.session.stored = Some(arrangement);
        self.open_shown_restored();
        any
    }

    /// Open the restored tabs that are shown now; the rest wait.
    pub(super) fn open_shown_restored(&mut self) {
        for key in session::shown_restored(&self.shell) {
            let Some(path) = self.shell.restored.get(key).map(|f| f.path.clone()) else {
                continue;
            };
            match self.ide.open_file(&path) {
                Ok(doc) => {
                    self.session.opened += 1;
                    if let Some(file) = session::take_restored(&mut self.shell, key, doc) {
                        if let (Some((line, column)), Some(d)) =
                            (file.cursor, self.ide.document(doc))
                        {
                            let at = d.text.position_to_char(TextPosition::new(
                                line as usize,
                                column as usize,
                            ));
                            self.ide.set_selection(doc, Selection::caret(at));
                        }
                        let view = self.views.entry(doc).or_default();
                        view.scroll_to_caret = true;
                        if !file.folds.is_empty() {
                            view.restore_folds =
                                Some((Instant::now() + RESTORE_FOLDS_WITHIN, file.folds));
                        }
                    }
                }
                Err(err) => {
                    // Gone or unreadable since: drop the tab, say why.
                    self.shell.restored.remove(key);
                    self.shell.groups.forget(&TabKey::Restored(key));
                    self.notify(Notice::Warning(format!(
                        "{} could not be reopened: {err}",
                        path.display()
                    )));
                }
            }
        }
    }

    /// A restored tab's strip name, icon and tooltip.
    pub(super) fn restored_tab_info(
        &self,
        key: u64,
    ) -> Option<(
        String,
        ide_workbench::model::file_icons::FileIcon,
        bool,
        String,
    )> {
        let file = self.shell.restored.get(key)?;
        let name = file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some((
            name,
            ide_workbench::model::file_icons::of_file(&self.ide, &file.path),
            false,
            file.path.display().to_string(),
        ))
    }

    /// Close a restored tab that was never opened.
    pub(super) fn close_restored_tab(&mut self, group: usize, key: u64) {
        let path = self.shell.restored.get(key).map(|f| f.path.clone());
        let still_open = self.shell.close_tab(group, TabKey::Restored(key), path);
        if !still_open {
            self.shell.restored.remove(key);
        }
    }

    /// Open `path` as File > Open would (tests).
    #[cfg(test)]
    pub(super) fn open_path_for_test(&mut self, path: &std::path::Path) {
        self.open_file(path);
    }
}
