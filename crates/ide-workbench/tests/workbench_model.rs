//! The workbench model against a real core: the one command path, core
//! invalidations reaching views, and tabs following documents the core
//! closed. No window.

use ide_core::commands::{CommandContext, CommandDescriptor, MenuLocation};
use ide_core::config::{ConfigPaths, WorkbenchLayout};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::commands::{self, FRONTEND, Ran, Scene};
use ide_workbench::model::events;
use ide_workbench::model::tabs::Groups;
use ide_workbench::model::views::{ViewSet, show_view};

fn ide(name: &str) -> (Ide, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nf-model-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    std::fs::create_dir_all(dir.join("ws")).unwrap();
    std::fs::write(dir.join("ws/a.txt"), "alpha\n").unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    (ide, dir)
}

#[test]
fn every_surface_runs_through_the_core() {
    let (mut ide, dir) = ide("commands");
    let refused = ide.register_commands([CommandDescriptor::frontend(
        FRONTEND,
        "view.toggleExplorer",
        "Toggle Explorer",
        "View",
        &[CommandContext::Workspace],
    )]);
    assert!(refused.is_empty());
    let palette = commands::entries(ide.commands(), MenuLocation::Palette, &Scene::default());
    assert!(
        palette
            .iter()
            .any(|e| e.id == "view.toggleExplorer" && !e.enabled)
    );

    // No folder: the core refuses with its reason.
    match commands::run(&mut ide, "view.toggleExplorer", None, &Scene::default()) {
        Ran::Refused(reason) => assert!(reason.contains("folder"), "{reason}"),
        other => panic!("{other:?}"),
    }
    ide.open_workspace(&dir.join("ws")).unwrap();
    let scene = Scene {
        workspace: true,
        ..Scene::default()
    };
    assert_eq!(
        commands::run(&mut ide, "view.toggleExplorer", None, &scene),
        Ran::Frontend("view.toggleExplorer".into())
    );
    // A core command the core carries out itself.
    let doc = ide.open_file(&dir.join("ws/a.txt")).unwrap();
    let editor = Scene {
        editor: true,
        ..scene
    };
    assert_eq!(
        commands::run(&mut ide, "edit.selectAll", Some(doc), &editor),
        Ran::Done
    );
    assert!(matches!(
        commands::run(&mut ide, "no.such.command", None, &scene),
        Ran::Refused(_)
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_changes_reach_shown_views_and_closed_documents_leave_their_tabs() {
    let (mut ide, dir) = ide("events");
    ide.open_workspace(&dir.join("ws")).unwrap();
    let doc = ide.open_file(&dir.join("ws/a.txt")).unwrap();
    let mut layout = WorkbenchLayout::default();
    let mut views = ViewSet::default();
    let all = |_: &str| true;
    views.frame(&layout, &all);
    let mut tabs = Groups::default();
    tabs.open(doc);
    tabs.split(doc);
    ide.take_invalidations();

    ide.register_commands([CommandDescriptor::frontend(
        FRONTEND,
        "view.x",
        "X",
        "View",
        &[],
    )]);
    ide.close_document(doc, true).unwrap();
    let fx = events::route(ide.take_invalidations(), &mut views);
    assert!(fx.commands, "registry change reaches menus");
    let wire = ide_core::invalidations::document(doc);
    // Adapter (NF-007 ledger): the core does not mark `DocumentClosed`
    // yet, so the workbench forgets the tabs of a document it closed
    // itself. Once the core marks it, the same `forget` runs from the
    // routed effects and this adapter goes.
    assert!(fx.closed.is_empty() || fx.closed == [wire], "{fx:?}");
    tabs.forget(&doc);
    assert!(!tabs.is_open(&doc));
    assert_eq!(tabs.groups.len(), 1);

    show_view(&mut layout, "explorer");
    assert!(views.frame(&layout, &all).iter().all(|s| !s.build));
    let _ = std::fs::remove_dir_all(&dir);
}
