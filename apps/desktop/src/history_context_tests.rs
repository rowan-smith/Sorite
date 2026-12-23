//! P4-032 in the native workbench: the History section of the Version
//! Control tool window reads nothing while closed; opened, it shows the
//! active file's history context; Show History of Symbol at Caret opens
//! the symbol's lines as a history tab.

use std::path::Path;

use egui_kittest::kittest::Queryable;
use ide_core::history_context::{HistoryContextState, SymbolPart};
use ide_workbench::model::shell::TabKey;

use super::kit::{Workspace, frames, wait_for_label, wait_until};

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Ann",
            "-c",
            "user.email=ann@example.invalid",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", root)
        .output()
        .expect("this test needs git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

#[test]
fn the_history_section_reads_only_while_open_and_opens_a_symbols_history() {
    let ws = Workspace::new().file("lib.rs", "pub fn total() -> i64 {\n    1\n}\n");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Add total"]);
    std::fs::write(ws.path("lib.rs"), "pub fn total() -> i64 {\n    2\n}\n").unwrap();
    git(&ws.root, &["commit", "-q", "-am", "Change total"]);
    let mut h = ws.open_file("lib.rs");
    // The caret inside `total`.
    {
        let app = h.state_mut();
        let doc = app.active().unwrap();
        app.ide
            .set_selection(doc, ide_core::text::Selection::caret(4));
    }
    h.state_mut().show_view("vcs");
    frames(&mut h, 4);
    // Closed: nothing asked, nothing read.
    assert!(h.state().ide.history_context().is_none());
    h.get_by_label("History of the current file").click();
    wait_until(&mut h, "the history context", |app| {
        matches!(
            app.ide.history_context().map(|v| &v.state),
            Some(HistoryContextState::Ready(_))
        )
    });
    frames(&mut h, 2);
    wait_for_label(&mut h, "History of lib.rs");
    match &h.state().ide.history_context().unwrap().state {
        HistoryContextState::Ready(c) => {
            assert_eq!(c.file.revisions, 2);
            assert!(
                matches!(&c.symbol, SymbolPart::Ready(s) if s.name == "total"),
                "{:?} at line {}",
                c.symbol,
                h.state().ide.history_context().unwrap().line
            );
        }
        other => panic!("{other:?}"),
    }
    // The symbol's history in a tab.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("vcs.symbolHistory", &ctx);
    wait_until(&mut h, "the symbol's history tab", |app| {
        let Some(TabKey::History(id)) = app.shell.groups.groups[app.shell.groups.active].active
        else {
            return false;
        };
        app.ide
            .vcs_history(id)
            .is_some_and(|v| !v.loading && v.revisions.len() == 2)
    });
    frames(&mut h, 2);
    let Some(TabKey::History(id)) =
        h.state().shell.groups.groups[h.state().shell.groups.active].active
    else {
        unreachable!("waited for it")
    };
    let view = h.state().ide.vcs_history(id).unwrap();
    assert_eq!(
        ide_workbench::model::vcs_history::title(view),
        "History of total in lib.rs"
    );
    assert!(h.query_all_by_label("History of total in lib.rs").count() >= 1);
}
