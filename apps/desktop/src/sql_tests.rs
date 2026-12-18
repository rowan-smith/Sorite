//! SQL in the native workbench (MV-3, owner decision 2026-12-17): the
//! bundled `sorite.sql` analyser's diagnostics in Problems, keyword
//! completion and Format Document in a `.sql` file, and a saved
//! PostgreSQL plan (`EXPLAIN (FORMAT JSON)`) opened as a read-only plan
//! tab. Nothing here needs a database or an external tool, so it runs on
//! every system in every run. Connections, introspection and query
//! execution are not implemented (P4-028, P4-029).

use egui::{Key, Modifiers};
use ide_core::artifacts::DocumentView;
use ide_core::commands::ids;
use ide_workbench::model::shell::TabKey;

use super::kit::{Workspace, active_text, frames, wait_until};
use super::*;

#[test]
fn a_sql_file_is_checked_completed_and_formatted_and_a_saved_plan_opens() {
    // An unterminated string: a lexical error on line 2.
    let ws = Workspace::new().file(
        "q.sql",
        "create table app.t (a int);\nselect a from app.t where a = 'open;\n",
    );
    let mut h = ws.open_file("q.sql");
    let path = ws.path("q.sql");

    // ---- Diagnostics in Problems; the row takes the caret there --------
    wait_until(&mut h, "the SQL diagnostic", |app| {
        app.ide.problems().iter().any(|f| {
            f.path == path
                && f.problems.iter().any(|p| {
                    p.position.line == 1 && p.severity == ide_core::documents::Severity::Error
                })
        })
    });
    let problem = h
        .state()
        .ide
        .problems()
        .into_iter()
        .find(|f| f.path == path)
        .unwrap()
        .problems
        .into_iter()
        .find(|p| p.position.line == 1)
        .unwrap();
    assert!(
        problem.message.contains("never closed"),
        "{}",
        problem.message
    );
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    let (message, detail) = ide_workbench::model::problems::row_text(&problem);
    h.get_by_label(&format!(
        "{} {message} {detail}",
        ide_workbench::model::problems::severity_label(problem.severity)
    ))
    .click();
    frames(&mut h, 2);
    assert_eq!(caret(h.state()).0, 1, "the row moved the caret to line 2");

    // Fix the string: the diagnostic goes.
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 1);
    h.get_by_label("Editor: q.sql").click();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::End);
    h.event(egui::Event::Text("';".into()));
    wait_until(&mut h, "the diagnostic to clear", |app| {
        !app.ide.problems().iter().any(|f| f.path == path)
    });

    // ---- Keyword completion: Ctrl+Space after "ord" ---------------------
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    h.event(egui::Event::Text("select a from app.t ord".into()));
    frames(&mut h, 2);
    let typed = active_text(h.state());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    wait_until(&mut h, "completion", |app| {
        app.ide
            .completion()
            .is_some_and(|c| !c.loading && !c.entries.is_empty())
    });
    let index = h
        .state()
        .ide
        .completion()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.label.eq_ignore_ascii_case("order"))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                h.state()
                    .ide
                    .completion()
                    .unwrap()
                    .entries
                    .iter()
                    .map(|e| e.label.clone())
                    .collect::<Vec<_>>()
            )
        });
    for _ in 0..index {
        h.key_press(Key::ArrowDown);
    }
    h.step();
    h.key_press(Key::Enter);
    wait_until(&mut h, "the completion", |app| active_text(app) != typed);
    let completed = active_text(h.state());
    assert!(
        completed.to_ascii_lowercase().ends_with("app.t order"),
        "{completed:?}"
    );

    let end = completed.chars().count();
    let doc = h.state().active().unwrap();
    let head = h.state().ide.document(doc).unwrap().selection.head;
    assert_eq!(head, end, "the caret is after the completed word");
    // ---- Format Document ------------------------------------------------
    h.event(egui::Event::Text(" by a;".into()));
    frames(&mut h, 2);
    let before = active_text(h.state());
    super::command(&mut h, ids::FORMAT_DOCUMENT);
    wait_until(&mut h, "the formatted document", |app| {
        active_text(app) != before
    });
    let formatted = active_text(h.state());
    // The formatter keeps the keywords' case and puts each clause on its
    // own line.
    assert_eq!(
        formatted,
        "create table\n    app.t (a int);\nselect\n    a\nfrom\n    app.t\nwhere\n    a = 'open;';\nselect\n    a\nfrom\n    app.t\norder by\n    a;",
    );
    // One undo step back to the text before formatting.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(
        active_text(h.state()),
        before,
        "formatting is one undo step"
    );

    // ---- A saved PostgreSQL plan opens as a read-only plan tab ----------
    let plan = ws.path("join.json");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/languages/sql/tests/fixtures/pg16-analyze-join.json"),
        &plan,
    )
    .unwrap();
    let plan = ide_core::workspace::canonicalize(&plan).unwrap();
    h.state_mut().inspect_artifact_path(&plan);
    let id = match h.state().shell.active_tab() {
        Some(TabKey::Artifact(id)) => id,
        other => panic!("the plan's tab is active: {other:?}"),
    };
    wait_until(&mut h, "the plan", |app| {
        let page = app.artifact_tabs.pages.get(id);
        let entry = app.ide.artifact(id);
        matches!(
            (page.and_then(|p| p.document.clone()), entry),
            (Some(key), Some(e)) if matches!(e.document(&key), Some(DocumentView::Ready(_)))
        )
    });
    frames(&mut h, 2);
    assert!(h.query_by_label("Read-only").is_some(), "read-only tab");
    let inspection = h
        .state()
        .ide
        .artifact(id)
        .unwrap()
        .inspection()
        .unwrap()
        .clone();
    let (rows, _) = ide_workbench::model::artifacts::rows(&inspection, "");
    assert!(
        rows.iter()
            .any(|r| r.label.contains("Join") || r.label.contains("Loop")),
        "a join node is listed: {:?}",
        rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>()
    );
}
