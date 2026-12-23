//! Workspace session restore in the workbench (P4-010): the editor groups
//! turned into the core's [`EditorSession`] and back.
//!
//! Restoring is lazy. A file tab comes back as [`TabKey::Restored`]: a name
//! in the strip and a record here, nothing opened in the core and no
//! language service asked. The frontend opens it the first time the tab is
//! shown ([`take_restored`]), then puts the cursor and first visible line
//! back. A contributed tab comes back as an inert placeholder
//! ([`ContributedTabs::open_restored`]); its service is asked nothing until
//! the tab is shown. Tabs that cannot be saved (artifacts, comparisons,
//! history, previews, documentation pages) are not part of a session.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::workspace_session::{EditorSession, GroupSession, TabSession};

use super::contributed_tabs::ContributedTabs;
use super::shell::{Shell, TabKey};
use super::tabs::{Group, Groups};

/// A restored file tab not opened yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredFile {
    pub path: PathBuf,
    /// Zero-based line and column (characters).
    pub cursor: Option<(u32, u32)>,
    pub top_line: u32,
    /// Folded blocks (header line, last folded line), restored where the
    /// header still folds (P4-023).
    pub folds: Vec<(u32, u32)>,
}

/// The restored file tabs of a window, by key, and the saved tabs that
/// could not be put on a strip.
#[derive(Debug, Default)]
pub struct RestoredFiles {
    files: BTreeMap<u64, RestoredFile>,
    next: u64,
    /// Contributed tabs left out at restore (their extension is off or
    /// gone, over the inert limit), with the saved group they were in.
    /// They are written back with the session, so the arrangement is kept
    /// until their extension returns; never shown or activated.
    held: Vec<(usize, TabSession)>,
}

impl RestoredFiles {
    pub fn get(&self, key: u64) -> Option<&RestoredFile> {
        self.files.get(&key)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn insert(&mut self, file: RestoredFile) -> u64 {
        let key = self.next;
        self.next += 1;
        self.files.insert(key, file);
        key
    }

    /// Saved tabs kept for the session but not on any strip.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Forget `key` (its tab closed or was opened).
    pub fn remove(&mut self, key: u64) -> Option<RestoredFile> {
        self.files.remove(&key)
    }
}

/// What a frontend needs to save one document tab.
pub trait EditorPositions {
    /// The first visible line of `doc` in the active group's view, if the
    /// frontend tracks it.
    fn top_line(&self, doc: DocumentId) -> u32;
    /// The folded blocks of `doc` in the active group's view (header
    /// line, last folded line), if the frontend folds.
    fn folds(&self, _doc: DocumentId) -> Vec<(u32, u32)> {
        Vec::new()
    }
}

impl EditorPositions for () {
    fn top_line(&self, _doc: DocumentId) -> u32 {
        0
    }
}

/// The session of `shell`'s groups, for [`Ide::store_session`].
pub fn capture(
    shell: &Shell,
    ide: &Ide,
    contributed: &ContributedTabs,
    positions: &dyn EditorPositions,
) -> EditorSession {
    let mut groups = Vec::new();
    let mut active_group = 0;
    for (index, group) in shell.groups.groups.iter().enumerate() {
        let mut tabs = Vec::new();
        let mut pinned = 0;
        let mut active = None;
        for key in &group.tabs {
            let tab = match *key {
                TabKey::Document(doc) => ide.document(doc).filter(|d| !d.untitled).map(|d| {
                    let at = d.text.char_to_position(d.selection.head);
                    TabSession::File {
                        path: d.path.clone(),
                        cursor: Some((at.line as u32, at.column as u32)),
                        top_line: positions.top_line(doc),
                        folds: {
                            let mut folds = positions.folds(doc);
                            folds.truncate(ide_core::workspace_session::MAX_SESSION_FOLDS);
                            folds
                        },
                    }
                }),
                TabKey::Restored(n) => shell.restored.get(n).map(|f| TabSession::File {
                    path: f.path.clone(),
                    cursor: f.cursor,
                    top_line: f.top_line,
                    folds: f.folds.clone(),
                }),
                TabKey::Contributed(tab) => {
                    match (contributed.type_of(tab), contributed.token_of(tab)) {
                        (Some(tab_type), Some(token)) => Some(TabSession::Contributed {
                            tab_type: tab_type.to_owned(),
                            token: token.to_owned(),
                        }),
                        _ => None,
                    }
                }
                _ => None,
            };
            let Some(tab) = tab else {
                continue;
            };
            if group.pinned.contains(key) {
                pinned += 1;
            }
            if group.active.as_ref() == Some(key) {
                active = Some(tabs.len());
            }
            tabs.push(tab);
        }
        if tabs.is_empty() {
            continue;
        }
        if index == shell.groups.active {
            active_group = groups.len();
        }
        groups.push(GroupSession {
            tabs,
            pinned,
            active,
        });
    }
    // Tabs left out at restore stay in the saved arrangement, in their
    // group (or the last one), within the session's bound.
    let mut room = ide_core::workspace_session::MAX_SESSION_TABS
        .saturating_sub(groups.iter().map(|g| g.tabs.len()).sum());
    for (group, tab) in &shell.restored.held {
        if room == 0 {
            break;
        }
        if groups.is_empty() {
            groups.push(GroupSession {
                tabs: Vec::new(),
                pinned: 0,
                active: None,
            });
        }
        let at = (*group).min(groups.len() - 1);
        groups[at].tabs.push(tab.clone());
        room -= 1;
    }
    EditorSession {
        groups,
        active_group,
        history: shell.navigation.to_session(),
    }
}

/// Put `session` into an empty `shell` as restored tabs. Opens nothing.
/// Returns how many restored placeholders of unregistered tab types were
/// left out (over the inert limit).
pub fn restore(
    shell: &mut Shell,
    ide: &Ide,
    contributed: &mut ContributedTabs,
    session: &EditorSession,
) -> usize {
    let mut groups: Vec<Group<TabKey>> = Vec::new();
    let mut saved: Vec<(super::contributed_tabs::ContributedTab, usize, TabSession)> = Vec::new();
    for (index, g) in session
        .groups
        .iter()
        .take(super::tabs::MAX_GROUPS)
        .enumerate()
    {
        let mut group = Group::default();
        let mut keys = Vec::new();
        for (i, tab) in g.tabs.iter().enumerate() {
            let key = match tab {
                TabSession::File {
                    path,
                    cursor,
                    top_line,
                    folds,
                } => TabKey::Restored(
                    shell.restored.insert(RestoredFile {
                        path: path.clone(),
                        cursor: *cursor,
                        top_line: *top_line,
                        folds: folds
                            .iter()
                            .take(ide_core::workspace_session::MAX_SESSION_FOLDS)
                            .copied()
                            .collect(),
                    }),
                ),
                TabSession::Contributed { tab_type, token } => {
                    match contributed.open_restored(tab_type, token) {
                        Some(tab) => {
                            saved.push((
                                tab,
                                index,
                                TabSession::Contributed {
                                    tab_type: tab_type.clone(),
                                    token: token.clone(),
                                },
                            ));
                            TabKey::Contributed(tab)
                        }
                        // An invalid token or more instances than a type
                        // may have: kept in the saved arrangement anyway.
                        None => {
                            shell.restored.held.push((index, tab.clone()));
                            continue;
                        }
                    }
                }
            };
            if i < g.pinned {
                group.pinned.push(key);
            }
            if g.active == Some(i) {
                group.active = Some(key);
            }
            keys.push(key);
        }
        group.tabs = keys;
        if group.active.is_none() {
            group.active = group.tabs.first().copied();
        }
        if !group.tabs.is_empty() {
            groups.push(group);
        }
    }
    shell.navigation = super::navigation::NavigationHistory::from_session(&session.history);
    let dropped = contributed.trim_unavailable(ide);
    for tab in &dropped {
        if let Some((_, group, session)) = saved.iter().find(|(t, _, _)| t == tab) {
            shell.restored.held.push((*group, session.clone()));
        }
        for g in &mut groups {
            let key = TabKey::Contributed(*tab);
            g.tabs.retain(|k| *k != key);
            g.pinned.retain(|k| *k != key);
            if g.active == Some(key) {
                g.active = g.tabs.first().copied();
            }
        }
    }
    groups.retain(|g| !g.tabs.is_empty());
    if groups.is_empty() {
        return dropped.len();
    }
    let active = session.active_group.min(groups.len() - 1);
    shell.groups = Groups { groups, active };
    dropped.len()
}

/// The restored file tabs shown now: the active tab of each group, which
/// the frontend opens (the others wait until they are shown).
pub fn shown_restored(shell: &Shell) -> Vec<u64> {
    shell
        .groups
        .groups
        .iter()
        .filter_map(|g| match g.active {
            Some(TabKey::Restored(n)) => Some(n),
            _ => None,
        })
        .collect()
}

/// Turn restored tab `key` into `doc` everywhere it is shown, keeping its
/// place and pinned state. Returns the restored record (cursor, first
/// line) for the frontend to apply.
pub fn take_restored(shell: &mut Shell, key: u64, doc: DocumentId) -> Option<RestoredFile> {
    let file = shell.restored.remove(key)?;
    let new = TabKey::Document(doc);
    let old = TabKey::Restored(key);
    if shell.groups.is_open(&new) {
        // Already open (opened another way meanwhile): drop the duplicate.
        shell.groups.forget(&old);
    } else {
        shell.groups.replace(&old, new);
    }
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::layouts::Layouts;

    fn shell() -> Shell {
        let dir = tempfile::tempdir().unwrap();
        let layouts = Layouts::load(&dir.path().join("workbench.toml"), Some(dir.path()));
        Shell::new(layouts)
    }

    fn file(path: &str, line: u32) -> TabSession {
        TabSession::File {
            path: PathBuf::from(path),
            cursor: Some((line, 0)),
            top_line: line,
            folds: Vec::new(),
        }
    }

    #[test]
    fn restoring_creates_keys_only_and_capture_gives_the_session_back() {
        let ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(tempfile::tempdir().unwrap().path()),
        ));
        let session = EditorSession {
            groups: vec![
                GroupSession {
                    tabs: (0..20).map(|i| file(&format!("/w/f{i}.rs"), i)).collect(),
                    pinned: 2,
                    active: Some(4),
                },
                GroupSession {
                    tabs: (0..20)
                        .map(|i| TabSession::Contributed {
                            tab_type: "sorite.ai.conversation".into(),
                            token: format!("c{i}"),
                        })
                        .collect(),
                    pinned: 0,
                    active: Some(0),
                },
            ],
            active_group: 0,
            ..Default::default()
        };
        let mut shell = shell();
        let mut tabs = ContributedTabs::default();
        // The conversation type is not registered here (AI is off): 16
        // inert placeholders stay, four are left out.
        let dropped = restore(&mut shell, &ide, &mut tabs, &session);
        assert_eq!(dropped, 4);
        assert_eq!(tabs.requests, 0, "a restored tab asked its service");
        assert_eq!(ide.documents().count(), 0);
        assert_eq!(shell.restored.len(), 20);
        assert_eq!(shell.groups.groups[0].tabs.len(), 20);
        assert_eq!(shell.groups.groups[1].tabs.len(), 16);
        assert_eq!(shown_restored(&shell).len(), 1);
        let back = capture(&shell, &ide, &tabs, &());
        assert_eq!(back.groups[0], session.groups[0]);
        // The four left out are written back too (P4-010 review).
        assert_eq!(back.groups[1].tabs, session.groups[1].tabs);
    }

    #[test]
    fn tabs_left_out_at_restore_stay_in_the_saved_arrangement() {
        let config = tempfile::tempdir().unwrap();
        let ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(config.path()),
        ));
        let mut shell = shell();
        let mut contributed = ContributedTabs::default();
        let extra = super::super::contributed_tabs::MAX_INERT_UNAVAILABLE + 4;
        let session = EditorSession {
            groups: vec![GroupSession {
                tabs: (0..extra)
                    .map(|i| TabSession::Contributed {
                        tab_type: "acme.off".into(),
                        token: format!("t{i}"),
                    })
                    .collect(),
                pinned: 0,
                active: Some(0),
            }],
            active_group: 0,
            ..Default::default()
        };
        let left_out = restore(&mut shell, &ide, &mut contributed, &session);
        assert_eq!(left_out, 4);
        assert_eq!(shell.restored.held(), 4);
        let shown: usize = shell.groups.groups.iter().map(|g| g.tabs.len()).sum();
        assert_eq!(shown, extra - 4);
        // Saving writes every tab back, the left-out ones included.
        let saved = capture(&shell, &ide, &contributed, &());
        let tokens: Vec<String> = saved.groups[0]
            .tabs
            .iter()
            .filter_map(|t| match t {
                TabSession::Contributed { token, .. } => Some(token.clone()),
                TabSession::File { .. } => None,
            })
            .collect();
        assert_eq!(tokens.len(), extra);
        for i in 0..extra {
            assert!(tokens.contains(&format!("t{i}")), "t{i} kept");
        }
    }

    #[test]
    fn a_shown_tab_becomes_its_document_in_place() {
        let mut shell = shell();
        let ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(tempfile::tempdir().unwrap().path()),
        ));
        let mut tabs = ContributedTabs::default();
        let session = EditorSession {
            groups: vec![GroupSession {
                tabs: vec![file("/w/a.rs", 3), file("/w/b.rs", 7)],
                pinned: 1,
                active: Some(0),
            }],
            active_group: 0,
            ..Default::default()
        };
        restore(&mut shell, &ide, &mut tabs, &session);
        let key = shown_restored(&shell)[0];
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn a() {}\n").unwrap();
        let mut ide = ide;
        let doc = ide.open_file(&dir.path().join("a.rs")).unwrap();
        let record = take_restored(&mut shell, key, doc).unwrap();
        assert_eq!(record.cursor, Some((3, 0)));
        let g = &shell.groups.groups[0];
        assert_eq!(g.tabs[0], TabKey::Document(doc));
        assert_eq!(g.pinned, [TabKey::Document(doc)]);
        assert_eq!(g.active, Some(TabKey::Document(doc)));
        assert!(matches!(g.tabs[1], TabKey::Restored(_)));
        assert!(take_restored(&mut shell, key, doc).is_none());
    }
}
