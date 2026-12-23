//! P4-010: the native window restores a folder's session lazily. Twenty
//! restored tabs open only the ones shown, a hidden tab opens when it is
//! first shown with its cursor back, conversation tabs stay inert
//! placeholders, and the arrangement is saved and comes back.

use std::path::PathBuf;
use std::time::Instant;

use egui_kittest::Harness;
use ide_core::text::TextPosition;
use ide_core::workspace_session::{EditorSession, GroupSession, TabSession};
use ide_workbench::model::shell::TabKey;

use super::super::SoriteApp;
use super::kit::{Workspace, frames, wait_until};

fn workspace() -> Workspace {
    let mut ws = Workspace::new().settings("[startup]\nmode = \"restoreSession\"\n");
    for i in 0..20 {
        let text: String = (0..40).map(|l| format!("// file {i} line {l}\n")).collect();
        ws = ws.file(&format!("src/f{i:02}.rs"), &text);
    }
    ws
}

fn files(ws: &Workspace) -> Vec<PathBuf> {
    (0..20)
        .map(|i| ws.path(&format!("src/f{i:02}.rs")))
        .collect()
}

/// Store `session` for the workspace as a previous run would have.
fn previous_run(ws: &Workspace, session: EditorSession) {
    let mut ide = ide_core::Ide::new(ide_core::IdeOptions::new(
        ide_core::config::ConfigPaths::at(&ws.config),
    ));
    ide.open_workspace(&ws.root).unwrap();
    ide.store_session(session);
    ide.shutdown();
}

fn twenty_and_conversations(ws: &Workspace) -> EditorSession {
    EditorSession {
        groups: vec![
            GroupSession {
                tabs: files(ws)
                    .into_iter()
                    .enumerate()
                    .map(|(i, path)| TabSession::File {
                        path,
                        cursor: Some((i as u32 + 10, 3)),
                        top_line: i as u32,
                        folds: Vec::new(),
                    })
                    .collect(),
                pinned: 1,
                active: Some(7),
            },
            GroupSession {
                tabs: (0..20)
                    .map(|i| TabSession::Contributed {
                        tab_type: ide_core::ai_workbench::CONVERSATION_TAB.into(),
                        token: format!("conversation-{i}"),
                    })
                    .collect(),
                pinned: 0,
                active: Some(0),
            },
        ],
        active_group: 0,
        ..Default::default()
    }
}

fn cursor(app: &SoriteApp, doc: ide_core::documents::DocumentId) -> TextPosition {
    let d = app.ide.document(doc).unwrap();
    d.text.char_to_position(d.selection.head)
}

#[test]
fn twenty_restored_tabs_open_only_the_shown_ones() {
    let ws = workspace();
    previous_run(&ws, twenty_and_conversations(&ws));
    let started = Instant::now();
    let mut h: Harness<'static, SoriteApp> = ws.open();
    frames(&mut h, 3);
    let restored_in = started.elapsed();
    eprintln!(
        "warm start with 40 restored tabs: {:?} to the third frame, {} documents open",
        restored_in,
        h.state().ide.documents().count()
    );
    let app = h.state();
    // Only the shown file tab is open; nineteen wait as restored tabs.
    assert_eq!(app.ide.documents().count(), 1);
    assert_eq!(app.session.opened, 1);
    assert_eq!(app.shell.restored.len(), 19);
    let left = &app.shell.groups.groups[0];
    assert_eq!(left.tabs.len(), 20);
    assert_eq!(left.pinned.len(), 1);
    let Some(TabKey::Document(doc)) = left.active else {
        panic!("{:?}", left.active)
    };
    assert_eq!(app.ide.document(doc).unwrap().path, files(&ws)[7]);
    assert_eq!(cursor(app, doc), TextPosition::new(17, 3));
    // Conversation tabs are inert: no service asked, no language service.
    let right = &app.shell.groups.groups[1];
    assert_eq!(
        right.tabs.len(),
        16,
        "at most 16 placeholders of a type that is off"
    );
    assert_eq!(app.contributed_tabs.requests, 0);

    // Showing a hidden tab opens it, with its cursor.
    let hidden = left.tabs[12];
    assert!(matches!(hidden, TabKey::Restored(_)));
    h.state_mut().shell.groups.focus_group(0);
    h.state_mut().shell.open(hidden);
    wait_until(&mut h, "the hidden tab to open", |app| {
        app.ide.documents().count() == 2
    });
    let app = h.state();
    let Some(TabKey::Document(doc)) = app.shell.groups.groups[0].active else {
        panic!("a document is shown")
    };
    assert_eq!(app.ide.document(doc).unwrap().path, files(&ws)[12]);
    assert_eq!(cursor(app, doc), TextPosition::new(22, 3));
    assert_eq!(app.shell.groups.groups[0].tabs[12], TabKey::Document(doc));
    assert_eq!(app.contributed_tabs.requests, 0);
}

#[test]
fn the_arrangement_is_saved_and_comes_back() {
    let ws = workspace();
    let mut h = ws.open();
    let all = files(&ws);
    for path in &all[..3] {
        h.state_mut().open_path_for_test(path);
    }
    wait_until(&mut h, "three tabs", |app| app.ide.documents().count() == 3);
    frames(&mut h, 2);
    h.state_mut().save_session(true);
    h.state().ide.flush_session();
    let saved = h.state().capture_session();
    assert_eq!(saved.groups.len(), 1);
    assert_eq!(saved.groups[0].tabs.len(), 3);
    drop(h);

    let mut h = ws.open();
    frames(&mut h, 3);
    let back = h.state().capture_session();
    assert_eq!(back, saved);
    assert_eq!(h.state().ide.documents().count(), 1);
}

#[test]
fn a_deleted_file_is_not_reopened_and_says_so() {
    let ws = workspace();
    previous_run(&ws, twenty_and_conversations(&ws));
    std::fs::remove_file(ws.path("src/f07.rs")).unwrap();
    let mut h = ws.open();
    frames(&mut h, 3);
    let app = h.state();
    assert_eq!(app.shell.groups.groups[0].tabs.len(), 19);
    assert!(
        app.ide
            .notifications_since(0)
            .changed
            .iter()
            .any(|n| n.title.contains("no longer exist") || n.text.contains("no longer exist")),
        "a notice says a file is gone"
    );
}

#[test]
fn folds_are_saved_with_the_tab_and_put_back_where_they_still_fold() {
    let text = "fn a() {\n    one();\n    two();\n}\nfn b() {\n    three();\n}\n";
    let ws = Workspace::new()
        .settings("[startup]\nmode = \"restoreSession\"\n")
        .file("src/lib.rs", text);
    let path = ws.path("src/lib.rs");
    let mut h = ws.open();
    h.state_mut().open_path_for_test(&path);
    wait_until(&mut h, "the tab", |app| app.ide.documents().count() == 1);
    frames(&mut h, 2);
    let doc = h.state().ide.documents().next().unwrap().id;
    h.state_mut()
        .views
        .get_mut(&doc)
        .unwrap()
        .fold_commands
        .push(ide_workbench::model::folding::FoldCommand::FoldAll);
    frames(&mut h, 2);
    let folded = h.state().views[&doc].view(0).unwrap().folds().to_vec();
    assert_eq!(folded, vec![1..3, 5..6]);
    h.state_mut().save_session(true);
    h.state().ide.flush_session();
    let saved = h.state().capture_session();
    let TabSession::File { folds, .. } = &saved.groups[0].tabs[0] else {
        panic!("a file tab");
    };
    assert_eq!(folds, &vec![(0, 2), (4, 5)], "header and last hidden line");
    drop(h);

    // The second function no longer has a body to fold: only the first
    // fold comes back.
    std::fs::write(&path, "fn a() {\n    one();\n    two();\n}\nfn b() {}\n").unwrap();
    let mut h = ws.open();
    wait_until(&mut h, "the restored tab", |app| {
        app.ide.documents().count() == 1
    });
    let doc = h.state().ide.documents().next().unwrap().id;
    let start = Instant::now();
    while h
        .state()
        .views
        .get(&doc)
        .is_none_or(|v| v.restore_folds.is_some())
        && start.elapsed() < std::time::Duration::from_secs(10)
    {
        frames(&mut h, 1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        h.state().views[&doc].view(0).unwrap().folds(),
        &[std::ops::Range { start: 1, end: 3 }]
    );
}
