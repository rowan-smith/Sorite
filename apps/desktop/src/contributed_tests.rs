//! NF-022: views contributed through the core's presentation registry,
//! drawn by the window's own components. A synthetic query answers a tree
//! in two pages (as the core's PF-010 tests do); the view joins its dock,
//! asks for data only while shown, is a named tree to a screen reader,
//! works from the keyboard, loads its next page, refuses an extension's
//! view that holds no grant with the core's reason, and leaves when it is
//! unregistered.

use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::access::{AccessClass, Sensitivity};
use ide_core::ai::tools::{
    ExecutionPlan, ToolError, ToolInput, ToolLimits, ToolOutput, ToolStart, validate,
};
use ide_core::ai_tools::ToolSession;
use ide_core::capabilities::{Capability, CapabilityHandler, CostHints, NativeCapability, budget};
use ide_core::commands::ids;
use ide_core::commands::{
    CommandAction, CommandContext, CommandDescriptor, CommandHandler, CommandMeta, CommandSource,
    MenuLocation,
};
use ide_core::contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
use ide_core::presentation::{
    Dock, Presentation, Side, StatusItemDescriptor, StatusText, ViewContent, ViewDescriptor,
    ViewModelKind,
};
use ide_workbench::model::declarative::Data;
use ide_workbench::model::status;
use serde_json::{Value, json};

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, press, wait_until};

fn start_tree(
    _: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let page: Value = input.typed().unwrap_or(Value::Null);
    let content = if page.get("page").and_then(Value::as_str) == Some("2") {
        json!({"rows": [{"id": "c", "label": "Third"}]})
    } else {
        json!({
            "rows": [
                {"id": "a", "label": "First", "cells": [{"kind": "badge", "value": "3"}],
                 "children": [{"id": "a1", "label": "<b>Child</b>"}]},
                {"id": "b", "label": "Second",
                 "actions": [{"title": "Open", "command": "view.toggleRightSideBar"}]}
            ],
            "next": "2"
        })
    };
    Ok(ToolStart::Done(ToolOutput {
        content: content.to_string(),
        items: 1,
        ..ToolOutput::default()
    }))
}

fn tree_query() -> Capability {
    query("test.items", start_tree)
}

type Start = fn(
    &mut ToolSession<'_>,
    u64,
    &ToolInput,
    &ToolLimits,
    Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError>;

fn query(id: &str, start: Start) -> Capability {
    Capability {
        descriptor: CapabilityDescriptor {
            id: id.into(),
            version: 1,
            contract: ContractId::parse("sorite.capability.query").unwrap(),
            description: "A synthetic tree.".into(),
            output: "a tree page.".into(),
            input_schema: json!({"type": "object", "properties": {"page": {"type": "string"}}, "additionalProperties": false}),
            class: AccessClass::Query(Sensitivity::Structure),
            cost: CostHints {
                may_block: false,
                expected_bytes: 512,
            },
            limits: budget(1024 * 1024, 1024 * 1024, 10, Duration::from_secs(5)),
            origin: Origin::BuiltIn,
            tool: false,
            context: None,
        },
        handler: CapabilityHandler::Native(NativeCapability::Query {
            owner: "tests",
            validate: validate::page,
            start,
        }),
    }
}

fn tree_view(id: &str, title: &str, dock: Dock, origin: Origin) -> Presentation {
    Presentation::View(ViewDescriptor {
        id: id.into(),
        title: title.into(),
        icon: None,
        default_dock: dock,
        when: Vec::new(),
        content: ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: "test.items".into(),
        },
        refresh_on: vec!["vcs".into()],
        badge: None,
        origin,
    })
}

fn acme() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse("acme.views").unwrap(),
    }
}

fn launch() -> (Harness<'static, SoriteApp>, Workspace) {
    launch_in(Workspace::new().file("src/main.rs", "fn main() {}\n"))
}

fn launch_in(ws: Workspace) -> (Harness<'static, SoriteApp>, Workspace) {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    let ide = &mut h.state_mut().ide;
    ide.set_workspace_trust(true).unwrap();
    ide.register_capability(tree_query()).unwrap();
    ide.register_presentation(tree_view(
        "test.items",
        "Test Items",
        Dock::Bottom,
        Origin::BuiltIn,
    ))
    .unwrap();
    frames(&mut h, 3);
    (h, ws)
}

/// Whether a text label reads `text` (queries by label skip labels).
fn shows_text(h: &Harness<'static, SoriteApp>, text: &str) -> bool {
    h.query_all_by_role(Role::Label).any(|n| {
        let node = n.accesskit_node();
        node.label().as_deref() == Some(text) || node.value().as_deref() == Some(text)
    })
}

fn ready(app: &SoriteApp, view: &str) -> bool {
    matches!(
        app.contributed.get(view).map(|p| &p.data),
        Some(Data::Ready(_))
    )
}

#[test]
fn a_contributed_tree_view_is_shown_named_driven_by_keys_and_paged() {
    let (mut h, _ws) = launch();
    assert!(
        h.state().available_views().contains("test.items"),
        "the view joins the window's views"
    );
    // Not on the bar by default, and asks for nothing until shown.
    assert!(!h.state().shell_view_shown("test.items"));
    assert_eq!(h.state().contributed.requests, 0);
    frames(&mut h, 5);
    assert_eq!(h.state().contributed.requests, 0, "hidden: no requests");

    h.state_mut().show_view("test.items");
    wait_until(&mut h, "the tree to arrive", |app| ready(app, "test.items"));
    frames(&mut h, 3);
    let tree = h.get_by_role(Role::Tree);
    assert_eq!(tree.accesskit_node().label().as_deref(), Some("Test Items"));
    assert!(shows_text(&h, "From built-in"));
    // Rows named by label and cells; the child is still folded.
    let first = h.get_by_label("First, 3");
    assert_eq!(first.accesskit_node().role(), Role::TreeItem);
    assert!(h.query_by_label("<b>Child</b>").is_none());
    assert_every_control_named(h.root().accesskit_node());

    // Keyboard: focus the first row, expand it, go down into the child
    // (drawn as text, markup and all).
    first.focus();
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    frames(&mut h, 3);
    h.get_by_label("<b>Child</b>");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    frames(&mut h, 3);
    let focused = h
        .state()
        .contributed
        .get("test.items")
        .unwrap()
        .focused
        .clone();
    assert_eq!(focused.as_deref(), Some("a/a1"));
    // Down to Second; Enter runs its first action (a registered command).
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    frames(&mut h, 3);
    let before = h.state().shell.layout().right_visible;
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 3);
    assert_ne!(
        h.state().shell.layout().right_visible,
        before,
        "the action ran"
    );

    // The next page is added below.
    h.get_by_label("Load More").click();
    wait_until(&mut h, "the second page", |app| {
        app.contributed
            .get("test.items")
            .is_some_and(|p| p.rows().iter().any(|r| r.label == "Third"))
    });
    frames(&mut h, 3);
    h.get_by_label("Third");
    h.get_by_label("First, 3");

    // Hidden: the data is given back, and nothing more is asked for.
    h.state_mut().hide_view("test.items");
    frames(&mut h, 3);
    assert!(h.state().contributed.get("test.items").is_none());
    let asked = h.state().contributed.requests;
    frames(&mut h, 5);
    assert_eq!(h.state().contributed.requests, asked);
}

#[test]
fn an_extensions_view_without_a_grant_says_why_and_an_unregistered_one_leaves() {
    let (mut h, _ws) = launch();
    h.state_mut()
        .ide
        .register_presentation(tree_view(
            "acme.views/items",
            "Acme Items",
            Dock::Left,
            acme(),
        ))
        .unwrap();
    frames(&mut h, 3);
    assert!(h.state().available_views().contains("acme.views/items"));
    h.state_mut().show_view("acme.views/items");
    wait_until(&mut h, "the refusal", |app| {
        matches!(
            app.contributed.get("acme.views/items").map(|p| &p.data),
            Some(Data::Failed(_))
        )
    });
    frames(&mut h, 3);
    assert!(
        shows_text(&h, "From extension acme.views"),
        "the contributor is named"
    );
    let alert = h.get_by_role(Role::Alert);
    let why = alert.accesskit_node().label().unwrap_or_default();
    assert!(why.contains("holds no grant"), "{why}");

    // A view may not shadow a first-party one.
    let mut fake = tree_view("explorer", "Fake", Dock::Left, acme());
    if let Presentation::View(v) = &mut fake {
        v.id = "explorer".into();
    }
    assert!(h.state_mut().ide.register_presentation(fake).is_err());

    // Unregistered: it leaves the window and gives its data back.
    h.state_mut()
        .ide
        .unregister_presentation("acme.views/items", &acme())
        .unwrap();
    frames(&mut h, 4);
    assert!(!h.state().available_views().contains("acme.views/items"));
    assert!(h.state().contributed.get("acme.views/items").is_none());
}

fn insert_command(id: &str, title: &str, text: &str, menus: &[MenuLocation]) -> CommandDescriptor {
    CommandDescriptor {
        id: id.into(),
        title: title.into(),
        shortcut: None,
        source: CommandSource::Extension("acme.tools".into()),
        handler: CommandHandler::Declarative(CommandAction::InsertText(text.into())),
        meta: CommandMeta {
            when: vec![CommandContext::Editor],
            menus: menus.to_vec(),
            ..CommandMeta::default()
        },
    }
}

/// Commands an extension places on the toolbar, the Explorer's menu and a
/// tab's menu appear after the surface's own entries, are judged for that
/// surface, and run through the one command path as their contributor.
#[test]
fn an_extensions_commands_join_the_toolbar_explorer_and_tab_menus() {
    let (mut h, ws) = launch();
    let refused = h.state_mut().ide.register_commands([
        insert_command(
            "acme.tools/stamp",
            "Insert Stamp",
            "STAMP",
            &[MenuLocation::Toolbar, MenuLocation::TabContext],
        ),
        insert_command(
            "acme.tools/note",
            "Insert Note",
            "NOTE",
            &[MenuLocation::ExplorerContext],
        ),
    ]);
    assert!(refused.is_empty(), "{refused:?}");
    let main = ws.root.join("src/main.rs");
    h.state_mut().open_file(&main);
    // Opening reads the file on a worker; how many frames that takes
    // depends on the machine (a Windows runner took more than 4).
    wait_until(&mut h, "main.rs to open", |app| app.active().is_some());
    frames(&mut h, 2);
    let doc = h.state().active().expect("main.rs is open");
    let text = |h: &Harness<'static, SoriteApp>| {
        h.state().ide.document(doc).unwrap().text.text().to_string()
    };

    // The toolbar: one menu button with the extension's command.
    h.get_by_label("Extension Commands").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Insert Stamp").click();
    frames(&mut h, 3);
    assert!(text(&h).starts_with("STAMP"), "{}", text(&h));

    // The tab's menu: after Pin, Split Right and Close.
    h.get_by_role_and_label(Role::Tab, "main.rs, modified")
        .click_secondary();
    frames(&mut h, 4);
    assert!(
        h.query_by_label("Insert Note").is_none(),
        "placed only where its manifest says"
    );
    h.get_by_label("Insert Stamp").click();
    frames(&mut h, 3);
    assert!(text(&h).starts_with("STAMPSTAMP"), "{}", text(&h));

    // The Explorer's menu on a folder: the note command, enabled because
    // an editor is open (its context), run on the active document.
    h.state_mut().show_view("explorer");
    frames(&mut h, 3);
    h.get_by_role_and_label(Role::TreeItem, "src")
        .click_secondary();
    frames(&mut h, 4);
    assert!(h.query_by_label("Insert Stamp").is_none());
    h.get_by_label("Insert Note").click();
    frames(&mut h, 3);
    assert!(text(&h).starts_with("STAMPSTAMPNOTE"), "{}", text(&h));

    // Unregistered: gone from every surface.
    let origin = CommandSource::Extension("acme.tools".into());
    assert!(
        h.state_mut()
            .ide
            .unregister_command("acme.tools/stamp", &origin)
    );
    frames(&mut h, 3);
    assert!(h.query_by_label("Extension Commands").is_none());
}

fn start_status(
    _: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    Ok(ToolStart::Done(ToolOutput {
        content: json!({"text": "<b>3 queued</b>", "tooltip": "Jobs waiting"}).to_string(),
        items: 1,
        ..ToolOutput::default()
    }))
}

/// A status item whose text a capability answers: asked once when it is
/// registered, drawn as plain text with its contributor in the tooltip,
/// offered in the bar's menu; an extension's item without a grant is
/// never drawn (NF-R20).
#[test]
fn a_contributed_status_item_shows_its_capabilitys_text_as_plain_text() {
    let (mut h, _ws) = launch();
    let ide = &mut h.state_mut().ide;
    ide.register_capability(query("test.status", start_status))
        .unwrap();
    ide.register_presentation(Presentation::StatusItem(StatusItemDescriptor {
        id: "test.queue".into(),
        side: Side::Left,
        priority: 90,
        command: None,
        text: StatusText::Capability("test.status".into()),
        label: None,
        refresh_on: Vec::new(),
        tooltip: None,
        origin: Origin::BuiltIn,
    }))
    .unwrap();
    wait_until(&mut h, "the item's text", |app| {
        status::shown_entries(
            &app.ide,
            None,
            &app.shell.layout().options,
            &app.status_texts,
        )
        .iter()
        .any(|e| e.id == "test.queue")
    });
    frames(&mut h, 3);
    let asked = h.state().status_texts.requests;
    assert_eq!(asked, 1, "asked once");
    let entries = status::shown_entries(
        &h.state().ide,
        None,
        &h.state().shell.layout().options,
        &h.state().status_texts,
    );
    let e = entries.iter().find(|e| e.id == "test.queue").unwrap();
    assert_eq!(e.text, "<b>3 queued</b>", "markup stays text");
    assert_eq!(e.tooltip, "Jobs waiting\nFrom built-in");
    assert!(shows_text(&h, "<b>3 queued</b>"), "drawn on the bar");
    assert!(
        status::choices(&h.state().ide)
            .iter()
            .any(|(id, _)| id == "test.queue"),
        "the bar's menu can hide it"
    );
    frames(&mut h, 10);
    assert_eq!(
        h.state().status_texts.requests,
        asked,
        "not asked every frame"
    );

    // An extension's item without a grant: asked, refused by the core,
    // never drawn; unregistered, it is forgotten.
    let item = |origin| {
        Presentation::StatusItem(StatusItemDescriptor {
            id: "acme.views/queue".into(),
            side: Side::Right,
            priority: 90,
            command: None,
            text: StatusText::Capability("test.status".into()),
            label: None,
            refresh_on: Vec::new(),
            tooltip: None,
            origin,
        })
    };
    h.state_mut()
        .ide
        .register_presentation(item(acme()))
        .unwrap();
    // The registry changed: both items are asked again.
    wait_until(&mut h, "the refusal", |app| {
        app.status_texts.requests == asked + 2
    });
    frames(&mut h, 5);
    let entries = status::shown_entries(
        &h.state().ide,
        None,
        &h.state().shell.layout().options,
        &h.state().status_texts,
    );
    assert!(!entries.iter().any(|e| e.id == "acme.views/queue"));
    h.state_mut()
        .ide
        .unregister_presentation("acme.views/queue", &acme())
        .unwrap();
    frames(&mut h, 3);
    assert!(shows_text(&h, "<b>3 queued</b>"), "the other item stays");
}

/// A contributed view cannot act under a confirmation: with its row
/// focused and a confirmation open, Enter goes to the confirmation's
/// default (Cancel), and the row's action does not run.
#[test]
fn a_confirmation_keeps_the_keyboard_from_a_contributed_view() {
    let (mut h, ws) = launch();
    let main = ws.root.join("src/main.rs");
    h.state_mut().open_file(&main);
    wait_until(&mut h, "main.rs to open", |app| app.active().is_some());
    let doc = h.state().active().expect("main.rs is open");
    h.state_mut().show_view("test.items");
    wait_until(&mut h, "the tree to arrive", |app| ready(app, "test.items"));
    frames(&mut h, 3);
    h.get_by_label("First, 3").focus();
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    frames(&mut h, 3);
    let focused = h
        .state()
        .contributed
        .get("test.items")
        .unwrap()
        .focused
        .clone();
    assert_eq!(focused.as_deref(), Some("b"), "the row has the keyboard");
    let before = h.state().shell.layout().right_visible;
    h.state_mut().dialog = Some(super::super::Dialog::ConfirmSchemaDownload {
        doc,
        url: "https://example.com/schema.json".into(),
    });
    frames(&mut h, 5);
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 4);
    assert!(h.state().dialog.is_none(), "Cancel took the key");
    assert_eq!(
        h.state().shell.layout().right_visible,
        before,
        "the row's action did not run"
    );
}

fn start_never(
    _: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    Ok(ToolStart::Pending)
}

/// NF-008's slow and lost source, for a contributed view: a capability
/// that never answers. The view says it is loading, the window keeps
/// drawing and taking input, and when the call's time runs out the view
/// says why instead of waiting on.
#[test]
fn a_slow_contributed_view_shows_loading_never_blocks_and_then_says_why() {
    // A plain text file: no language server, whose failure on a system
    // without one would be another alert.
    let (mut h, ws) = launch_in(Workspace::new().file("notes.txt", "notes\n"));
    let mut slow = query("test.wait", start_never);
    // The call holds for 2.5 s: a frame that waited on it would take
    // most of that, far beyond the 750 ms allowed a frame below (the
    // margin is for a loaded runner, where the extended tier runs every
    // workspace test at once and a plain frame once took over 250 ms).
    slow.descriptor.limits = budget(1024 * 1024, 1024 * 1024, 10, Duration::from_millis(2500));
    let ide = &mut h.state_mut().ide;
    ide.register_capability(slow).unwrap();
    let mut view = tree_view("test.slow", "Slow Items", Dock::Bottom, Origin::BuiltIn);
    if let Presentation::View(v) = &mut view {
        v.content = ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: "test.wait".into(),
        };
    }
    ide.register_presentation(view).unwrap();
    let notes = ws.root.join("notes.txt");
    h.state_mut().open_file(&notes);
    frames(&mut h, 3);
    h.state_mut().show_view("test.slow");
    frames(&mut h, 4);
    assert!(h.query_by_label("Loading…").is_some(), "pending is shown");
    // Frames go on while the call is pending: no frame waits on it.
    for _ in 0..20 {
        let at = std::time::Instant::now();
        h.step();
        assert!(at.elapsed() < Duration::from_millis(750), "a frame waited");
    }
    let doc = h.state().active().unwrap();
    let before = h.state().ide.document(doc).unwrap().revision();
    // Typing in the editor goes on meanwhile.
    h.get_by_label("Editor: notes.txt").click();
    frames(&mut h, 2);
    h.get_by_label("Editor: notes.txt").type_text("x");
    frames(&mut h, 3);
    assert_ne!(h.state().ide.document(doc).unwrap().revision(), before);
    wait_until(&mut h, "the call to run out of time", |app| {
        matches!(
            app.contributed.get("test.slow").map(|p| &p.data),
            Some(Data::Failed(_))
        )
    });
    frames(&mut h, 3);
    assert!(h.query_by_label("Loading…").is_none());
    let alert = h.get_by_role(Role::Alert);
    assert!(
        !alert
            .accesskit_node()
            .label()
            .unwrap_or_default()
            .is_empty()
    );
}

/// The contributed tree in both themes as a scene summary (roles, names
/// and fills; text runs left out). After an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop contributed::the_contributed_view_scene`.
#[test]
fn the_contributed_view_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        let ws = Workspace::new()
            .file("src/main.rs", "fn main() {}\n")
            .settings(&format!("theme = \"builtin.{theme}\"\n"));
        let (mut h, ws) = launch_in(ws);
        h.state_mut().show_view("test.items");
        wait_until(&mut h, "the tree to arrive", |app| ready(app, "test.items"));
        frames(&mut h, 4);
        let scene: String = super::shell::scene_summary(&h, &ws)
            .lines()
            .filter(|l| !l.trim_start().starts_with("TextRun "))
            .map(|l| format!("{l}\n"))
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("contributed-{theme}-tree.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!(
                "the {theme} contributed view differs from {}:\n{diff}",
                path.display()
            );
        }
    }
}

// ---- contributed editor-area tabs (AW-002) -----------------------------------

fn describe_report(
    _: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let args: Value = input.typed().unwrap_or(Value::Null);
    let instance = args["instance"].as_str().unwrap_or_default().to_owned();
    let content = json!({
        "title": format!("Report {instance}"),
        "closeReason": "it is still being written",
    });
    Ok(ToolStart::Done(ToolOutput {
        content: content.to_string(),
        items: 1,
        ..ToolOutput::default()
    }))
}

fn tab_query(id: &str, start: Start) -> Capability {
    let mut c = query(id, start);
    c.descriptor.input_schema = json!({"type": "object", "properties": {"instance": {"type": "string"}, "page": {"type": "string"}}, "required": ["instance"], "additionalProperties": false});
    c.handler = CapabilityHandler::Native(NativeCapability::Query {
        owner: "tests",
        validate: validate::tab,
        start,
    });
    c
}

/// A synthetic, non-AI tab type: a declarative report with a description
/// and a reason to confirm closing.
fn with_report_tabs(h: &mut Harness<'static, SoriteApp>) {
    let ide = &mut h.state_mut().ide;
    ide.register_capability(tab_query("test.report.rows", start_tree))
        .unwrap();
    ide.register_capability(tab_query("test.report.describe", describe_report))
        .unwrap();
    ide.register_presentation(Presentation::TabType(
        ide_core::presentation::TabTypeDescriptor {
            id: "test.report".into(),
            title: "Report".into(),
            icon: None,
            content: ViewContent::Declarative {
                model: ViewModelKind::Tree,
                source: "test.report.rows".into(),
            },
            instances: ide_core::presentation::TabInstances::Many { max: 4 },
            describe: Some("test.report.describe".into()),
            restore: true,
            confirm_close: true,
            origin: Origin::BuiltIn,
        },
    ))
    .unwrap();
    frames(h, 2);
}

#[test]
fn a_contributed_tab_is_named_driven_by_keys_and_closes_like_a_file_tab() {
    use ide_workbench::model::shell::{Closed, TabKey};
    let (mut h, _ws) = launch();
    with_report_tabs(&mut h);
    let tab = h
        .state_mut()
        .open_contributed_tab("test.report", "weekly")
        .unwrap();
    let key = format!("tab:{}:{}", tab.kind.0, tab.instance);
    wait_until(&mut h, "the tab's rows", |app| ready(app, &key));
    frames(&mut h, 3);
    // Named by the service's title, its content a named tree with the
    // contributor shown.
    h.get_by_role_and_label(Role::Tab, "Report weekly");
    let tree = h.get_by_role(Role::Tree);
    assert_eq!(tree.accesskit_node().label().as_deref(), Some("Report"));
    assert!(shows_text(&h, "From built-in"));
    assert_every_control_named(h.root().accesskit_node());

    // Keyboard in the content: expand the first row, as in a view.
    h.get_by_label("First, 3").focus();
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    frames(&mut h, 3);
    h.get_by_label("<b>Child</b>");

    // Ctrl+W on it asks first, with the service's reason; Cancel keeps it.
    press(&mut h, Modifiers::COMMAND, Key::W);
    frames(&mut h, 2);
    assert!(matches!(
        h.state().dialog,
        Some(super::super::Dialog::ConfirmCloseTab { .. })
    ));
    assert!(shows_text(&h, "it is still being written"));
    h.get_by_label("Cancel").click();
    frames(&mut h, 2);
    assert!(h.state().shell.groups.is_open(&TabKey::Contributed(tab)));
    press(&mut h, Modifiers::COMMAND, Key::W);
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Button, "Close").click();
    frames(&mut h, 2);
    assert!(!h.state().shell.groups.is_open(&TabKey::Contributed(tab)));
    assert!(
        h.state().contributed.get(&key).is_none(),
        "its data is released"
    );
    assert_eq!(
        h.state().shell.closed.last(),
        Some(&Closed::Tab {
            tab_type: "test.report".into(),
            token: "weekly".into()
        })
    );
    // Reopen Closed Editor brings it back.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("view.reopenClosedEditor", &ctx);
    wait_until(&mut h, "the tab to reopen", |app| {
        app.shell
            .groups
            .groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .any(|t| t.contributed().is_some())
    });
    frames(&mut h, 3);
    h.get_by_role_and_label(Role::Tab, "Report weekly");
}

#[test]
fn a_contributed_tab_whose_type_is_gone_draws_a_placeholder_with_the_reason() {
    let (mut h, _ws) = launch();
    with_report_tabs(&mut h);
    // A tab of a type nothing registers (its extension is off).
    h.state_mut()
        .open_contributed_tab("acme.views/report", "x")
        .unwrap();
    frames(&mut h, 3);
    h.get_by_role_and_label(Role::Tab, "acme.views/report");
    assert!(
        h.query_all_by_role(Role::Status).any(|n| n
            .accesskit_node()
            .label()
            .is_some_and(|l| l.contains("off or not installed"))),
        "the reason is shown"
    );
    assert_every_control_named(h.root().accesskit_node());
}

/// Install the example of the authoring guide (`team-desk`) and agree to
/// its permission.
fn with_team_desk() -> (Harness<'static, SoriteApp>, Workspace, tempfile::TempDir) {
    let (mut h, ws) = launch();
    let out = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces/team-desk");
    let (package, _) = ide_core::extensions::package::build(&example, out.path()).unwrap();
    let idle = |app: &SoriteApp| !app.ide.extension_package().is_busy();
    h.state_mut().ide.check_extension_package(&package).unwrap();
    wait_until(&mut h, "the package check", idle);
    h.state_mut()
        .ide
        .install_extension_package(Default::default())
        .unwrap();
    wait_until(&mut h, "the package", idle);
    h.state_mut().ide.dismiss_extension_package();
    h.state_mut()
        .ide
        .grant_extension("example.team-desk", true)
        .unwrap();
    frames(&mut h, 4);
    (h, ws, out)
}

/// What a manifest describes, in the window (P4-035): its status item
/// opens its view, a row's command opens its tab, the table's cells are
/// read with their headings, and all of it leaves with the extension.
#[test]
fn a_manifests_view_tab_and_status_item_work_in_the_window() {
    let (mut h, _ws, _out) = with_team_desk();
    let ctx = h.ctx.clone();
    let asked = h.state().contributed.requests;
    wait_until(&mut h, "the status item", |app| {
        status::shown_entries(
            &app.ide,
            None,
            &app.shell.layout().options,
            &app.status_texts,
        )
        .iter()
        .any(|e| e.text == "Release blockers: 0")
    });
    frames(&mut h, 2);
    assert_eq!(
        h.state().contributed.requests,
        asked,
        "nothing is shown yet"
    );
    h.get_by_label_contains("Release blockers: 0").click();
    wait_until(&mut h, "the view", |app| {
        ready(app, "example.team-desk/release")
    });
    frames(&mut h, 3);
    assert!(shows_text(&h, "From extension example.team-desk"));
    assert_every_control_named(h.root().accesskit_node());

    // Written trees start open; a row offers its command by its title.
    h.get_by_label("Tell the owners").click_secondary();
    frames(&mut h, 4);
    h.get_by_label("Show Owners").click();
    wait_until(&mut h, "the tab", |app| {
        ready(app, "tab:example.team-desk/owners:")
            || app.contributed.views().any(|v| v.starts_with("tab:"))
    });
    frames(&mut h, 4);
    assert!(
        h.query_by_label("Basket, Owner: Checkout team, Channel: shop-basket")
            .is_some(),
        "a cell is read after its heading"
    );
    assert_every_control_named(h.root().accesskit_node());
    // The command shows the open tab again instead of a second one.
    let tabs = |h: &Harness<'static, SoriteApp>| h.state().contributed_tabs.open_tabs().count();
    assert_eq!(tabs(&h), 1);
    h.state_mut()
        .run_command("example.team-desk/show-owners", &ctx);
    frames(&mut h, 3);
    assert_eq!(tabs(&h), 1);

    // Text a query answers, with the extension's permission.
    h.state_mut().show_view("example.team-desk/tools");
    wait_until(&mut h, "the tools", |app| {
        ready(app, "example.team-desk/tools")
    });
    frames(&mut h, 3);

    h.state_mut()
        .ide
        .set_extension_enabled("example.team-desk", false)
        .unwrap();
    frames(&mut h, 4);
    let app = h.state();
    assert!(
        !app.available_views()
            .iter()
            .any(|v| v.starts_with("example."))
    );
    assert!(app.contributed.get("example.team-desk/tools").is_none());
    assert!(!shows_text(&h, "Release blockers: 0"));
}

/// A template fills the form; the configuration exists once the person
/// saves it, and stays theirs when the extension goes (P4-035).
#[test]
fn a_run_template_fills_the_form_and_saves_nothing_itself() {
    let (mut h, _ws, _out) = with_team_desk();
    let ctx = h.ctx.clone();
    h.state_mut().run_command(ids::EDIT_CONFIGURATIONS, &ctx);
    frames(&mut h, 3);
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 3);
    h.get_by_label("From Extensions").click();
    frames(&mut h, 3);
    h.get_by_label("Preview the Release Notes  ·  example.team-desk")
        .click();
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    assert!(
        h.state().ide.run_configurations().is_empty(),
        "only the form is filled"
    );
    h.get_by_label("OK").click();
    frames(&mut h, 3);
    let saved = h.state().ide.run_configuration("preview-the-release-notes");
    let saved = saved.or_else(|| h.state().ide.run_configuration("preview-notes"));
    assert_eq!(
        saved.map(|e| e.config.args.len()),
        Some(5),
        "{:?}",
        h.state().ide.run_configurations()
    );
    assert!(h.state().ide.run_sessions().is_empty(), "nothing started");
}
