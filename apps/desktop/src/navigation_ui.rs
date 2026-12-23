//! Back and forward in the native window (P4-011): the places the person
//! jumped between, recorded when a jump lands (definitions, references,
//! problems, search results) and kept with the folder's session. The
//! history is `ide_workbench::model::navigation`.

use ide_core::Notice;
use ide_core::workspace_session::{PlaceSession, TabSession};
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;

impl SoriteApp {
    /// Where the person is: the active group's active tab, with the
    /// caret for a file.
    pub(super) fn current_place(&self) -> Option<PlaceSession> {
        let group = self.shell.groups.active;
        let tab = match self.shell.groups.groups.get(group)?.active? {
            TabKey::Document(doc) => {
                let d = self.ide.document(doc).filter(|d| !d.untitled)?;
                let at = d.text.char_to_position(d.selection.head);
                TabSession::File {
                    path: d.path.clone(),
                    cursor: Some((at.line as u32, at.column as u32)),
                    top_line: 0,
                    folds: Vec::new(),
                }
            }
            TabKey::Restored(n) => {
                let f = self.shell.restored.get(n)?;
                TabSession::File {
                    path: f.path.clone(),
                    cursor: f.cursor,
                    top_line: f.top_line,
                    folds: Vec::new(),
                }
            }
            TabKey::Contributed(tab) => TabSession::Contributed {
                tab_type: self.contributed_tabs.type_of(tab)?.to_owned(),
                token: self.contributed_tabs.token_of(tab)?.to_owned(),
            },
            _ => return None,
        };
        Some(PlaceSession { group, tab })
    }

    /// A jump just landed: remember where it left from and where it is.
    pub(super) fn record_jump(&mut self) {
        let Some(to) = self.current_place() else {
            return;
        };
        let from = self.last_place.take();
        self.shell.navigation.jump(from, to.clone());
        self.last_place = Some(to);
    }

    /// Go back (or forward) to the previous place that still exists.
    pub(super) fn go_history(&mut self, forward: bool) {
        let here = self.current_place();
        let available = |p: &PlaceSession| match &p.tab {
            TabSession::File { path, .. } => path.is_file(),
            TabSession::Contributed { .. } => true,
        };
        let place = if forward {
            self.shell.navigation.forward(here, available)
        } else {
            self.shell.navigation.back(here, available)
        };
        let Some(place) = place else {
            return;
        };
        if place.group < self.shell.groups.groups.len() {
            self.shell.groups.active = place.group;
        }
        match place.tab {
            TabSession::File { path, cursor, .. } => match self.ide.open_file(&path) {
                Ok(doc) => {
                    self.show_document(doc);
                    if let Some((line, column)) = cursor {
                        self.ide
                            .go_to_line(doc, line as usize + 1, Some(column as usize + 1));
                    }
                    let group = self.shell.groups.active;
                    let view = self.views.entry(doc).or_default();
                    view.scroll_to_caret = true;
                    view.focus_pane(group);
                }
                Err(err) => self.notify(Notice::Warning(err.to_string())),
            },
            TabSession::Contributed { tab_type, token } => {
                if let Err(why) = self.open_contributed_tab(&tab_type, &token) {
                    self.notify(Notice::Warning(why));
                }
            }
        }
        self.last_place = self.current_place();
    }
}
