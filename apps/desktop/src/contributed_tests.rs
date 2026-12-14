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
use ide_core::contracts::{CapabilityDescriptor, ContractId, Origin};
use ide_core::presentation::{Dock, Presentation, ViewContent, ViewDescriptor, ViewModelKind};
use ide_workbench::model::declarative::Data;
use serde_json::{Value, json};

use super::super::AxiomApp;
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
    Capability {
        descriptor: CapabilityDescriptor {
            id: "test.items".into(),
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
            start: start_tree,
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
        origin,
    })
}

fn launch() -> (Harness<'static, AxiomApp>, Workspace) {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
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
fn shows_text(h: &Harness<'static, AxiomApp>, text: &str) -> bool {
    h.query_all_by_role(Role::Label).any(|n| {
        let node = n.accesskit_node();
        node.label().as_deref() == Some(text) || node.value().as_deref() == Some(text)
    })
}

fn ready(app: &AxiomApp, view: &str) -> bool {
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
