//! PF-010: the presentation registry (ADR 0051). The built-in view and
//! status lists are the oracle (`fixtures/presentation.txt`; regenerate
//! with UPDATE_PRESENTATION=1), registration and removal mark
//! invalidations, a hostile registrant is contained, a declarative view
//! queries nothing until asked, a synthetic second registrant's tree
//! arrives bounded and attributed, and a contributed view's data is asked
//! for with its contributor's grants only.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
use ide_core::access::{AccessClass, Sensitivity};
use ide_core::ai::tools::{
    ExecutionPlan, ToolError, ToolInput, ToolLimits, ToolOutput, ToolStart, validate,
};
use ide_core::ai_tools::ToolSession;
use ide_core::capabilities::{
    CallTicket, Capability, CapabilityHandler, CostHints, NativeCapability, budget,
};
use ide_core::config::ConfigPaths;
use ide_core::invalidations::{Invalidation, RegistryKind};
use ide_core::presentation::{
    BadgeData, BadgeLevel, RESERVED_BADGE_LEVELS, ViewBadge, badge_from_result,
};
use ide_core::presentation::{
    Cell, Dock, MAX_DEPTH, MAX_PER_ORIGIN, MAX_ROWS, MAX_TEXT, Presentation, PresentationError,
    Side, StatusData, StatusItemDescriptor, StatusText, TabInfoData, TabInstances,
    TabTypeDescriptor, TreePage, TreeRow, ViewContent, ViewData, ViewDescriptor, ViewModelKind,
};
use ide_core::{Ide, IdeOptions};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture { _dir: dir, ide }
}

fn acme() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse("acme.views").unwrap(),
    }
}

fn other() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse("other.views").unwrap(),
    }
}

// ---- a synthetic second registrant ------------------------------------------------

thread_local! {
    // Per test thread: tests run in parallel and the handler runs on the
    // caller's thread.
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ANSWER: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn start_tree(
    _: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    CALLS.with(|c| c.set(c.get() + 1));
    let page: Value = input.typed().unwrap_or(Value::Null);
    let content = ANSWER.with(|a| a.borrow().clone());
    let content = if content.is_empty() {
        // Two pages: the first names a cursor for the second.
        if page.get("page").and_then(Value::as_str) == Some("2") {
            json!({"rows": [{"id": "c", "label": "Third"}]}).to_string()
        } else {
            json!({
                "rows": [
                    {"id": "a", "label": "First", "cells": [{"kind": "badge", "value": "3"}],
                     "children": [{"id": "a1", "label": "Child"}]},
                    {"id": "b", "label": "Second",
                     "actions": [{"title": "Open", "command": "file.saveAll"}]}
                ],
                "next": "2"
            })
            .to_string()
        }
    } else {
        content
    };
    Ok(ToolStart::Done(ToolOutput {
        content,
        items: 1,
        ..ToolOutput::default()
    }))
}

fn tree_query(id: &str) -> Capability {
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
            origin: acme(),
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

fn tree_view(id: &str, source: &str, origin: Origin) -> Presentation {
    Presentation::View(ViewDescriptor {
        id: id.into(),
        title: "Acme items".into(),
        icon: Some("list-tree".into()),
        default_dock: Dock::Left,
        when: Vec::new(),
        content: ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: source.into(),
        },
        refresh_on: vec!["vcs".into()],
        badge: None,
        origin,
    })
}

fn wait(ide: &mut Ide, view: &str, ticket: CallTicket) -> Result<TreePage, String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match ide.view_data(view, ticket) {
            ViewData::Ready(page) => return Ok(page),
            ViewData::Failed(why) => return Err(why),
            ViewData::Pending => {}
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "timed out");
    }
}

// ---- tests ----------------------------------------------------------------------------

fn snapshot(ide: &Ide) -> String {
    let p = ide.presentation();
    let mut out = String::new();
    for v in p.views() {
        out += &format!(
            "view {} {:?} {:?} when={:?}\n",
            v.id, v.title, v.default_dock, v.when
        );
    }
    for a in p.activities() {
        out += &format!("activity {} {:?} {:?}\n", a.id, a.title, a.views);
    }
    for s in p.status_items() {
        out += &format!("status {} {:?} {}\n", s.id, s.side, s.priority);
    }
    out
}

/// Existing ids, titles, docks and order are kept: the oracle is the list
/// the WebView page and egui used before PF-010.
#[test]
fn built_in_views_and_status_items_are_unchanged() {
    let f = fixture();
    let got = snapshot(&f.ide);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/presentation.txt");
    if std::env::var_os("UPDATE_PRESENTATION").is_some() {
        fs::write(&path, &got).unwrap();
    }
    let want = fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "regenerate with UPDATE_PRESENTATION=1 if intended"
    );
    for v in f.ide.presentation().views() {
        assert_eq!(v.content, ViewContent::BuiltIn);
        assert_eq!(v.origin, Origin::BuiltIn);
    }
}

#[test]
fn registration_and_removal_mark_invalidations_and_never_reuse_ids() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide.take_invalidations();
    f.ide
        .register_presentation(tree_view("acme.views/items", "acme.items", acme()))
        .unwrap();
    let marks = f.ide.take_invalidations();
    assert!(marks.contains(&Invalidation::Registry {
        registry: RegistryKind::Presentation
    }));
    assert_eq!(
        f.ide.presentation().views().last().unwrap().id,
        "acme.views/items"
    );

    // Another origin may not remove it.
    assert!(matches!(
        f.ide.unregister_presentation("acme.views/items", &other()),
        Err(PresentationError::NotOwner { .. })
    ));
    // Built-ins stay.
    assert!(
        f.ide
            .unregister_presentation("explorer", &Origin::BuiltIn)
            .is_err()
    );

    f.ide
        .unregister_presentation("acme.views/items", &acme())
        .unwrap();
    let marks = f.ide.take_invalidations();
    assert!(marks.contains(&Invalidation::Registry {
        registry: RegistryKind::Presentation
    }));
    assert!(marks.contains(&Invalidation::Presentation));
    assert!(f.ide.presentation().view("acme.views/items").is_none());

    // The same origin may bring its view back; nobody else may take the id
    // (an adapter's ids are not namespaced by extension, so it could try).
    let adapter = Origin::External {
        adapter: ide_contracts::QualifiedId::parse("acme.adapter/bridge").unwrap(),
        name: "bridge".into(),
    };
    assert!(matches!(
        f.ide
            .register_presentation(tree_view("acme.views/items", "acme.items", adapter)),
        Err(PresentationError::Duplicate { .. })
    ));
    f.ide
        .register_presentation(tree_view("acme.views/items", "acme.items", acme()))
        .unwrap();
}

#[test]
fn status_items_have_one_stable_order() {
    let mut f = fixture();
    let item = |id: &str, side: Side, priority: i32| {
        Presentation::StatusItem(StatusItemDescriptor {
            id: id.into(),
            side,
            priority,
            command: Some("file.saveAll".into()),
            text: StatusText::Capability("sorite.vcs_status".into()),
            label: None,
            refresh_on: Vec::new(),
            tooltip: Some("Acme".into()),
            origin: acme(),
        })
    };
    f.ide
        .register_presentation(item("acme.views/b", Side::Right, 5))
        .unwrap();
    f.ide
        .register_presentation(item("acme.views/a", Side::Right, 5))
        .unwrap();
    let ids: Vec<_> = f
        .ide
        .presentation()
        .status_items()
        .iter()
        .filter(|s| s.side == Side::Right)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        &ids[..3],
        ["sorite.status.caret", "acme.views/a", "acme.views/b"]
    );
}

#[test]
fn a_hostile_registrant_is_refused() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    let mut refused = |entry: Presentation| f.ide.register_presentation(entry).unwrap_err();

    // Safety-critical chrome cannot be contributed.
    let trust = Presentation::StatusItem(StatusItemDescriptor {
        id: "sorite.status.trust".into(),
        side: Side::Left,
        priority: -100,
        command: None,
        text: StatusText::Capability("acme.items".into()),
        label: None,
        refresh_on: Vec::new(),
        tooltip: None,
        origin: acme(),
    });
    assert!(matches!(refused(trust), PresentationError::Reserved { .. }));

    // Not namespaced, markup-like control text, unknown data source,
    // built-in content, isolated content, unknown refresh kind, odd icon.
    assert!(matches!(
        refused(tree_view("items", "acme.items", acme())),
        PresentationError::Invalid { .. }
    ));
    let mut v = tree_view("acme.views/x", "acme.items", acme());
    if let Presentation::View(d) = &mut v {
        d.title = "Hi\u{1b}[31m".into();
    }
    assert!(matches!(refused(v), PresentationError::Invalid { .. }));
    assert!(matches!(
        refused(tree_view("acme.views/x", "acme.missing", acme())),
        PresentationError::Invalid { .. }
    ));
    for content in [ViewContent::BuiltIn, ViewContent::Isolated] {
        let mut v = tree_view("acme.views/x", "acme.items", acme());
        if let Presentation::View(d) = &mut v {
            d.content = content;
        }
        assert!(matches!(refused(v), PresentationError::Invalid { .. }));
    }
    let mut v = tree_view("acme.views/x", "acme.items", acme());
    if let Presentation::View(d) = &mut v {
        d.refresh_on = vec!["document".into()];
    }
    assert!(matches!(refused(v), PresentationError::Invalid { .. }));
    let mut v = tree_view("acme.views/x", "acme.items", acme());
    if let Presentation::View(d) = &mut v {
        d.icon = Some("../../x.svg".into());
    }
    assert!(matches!(refused(v), PresentationError::Invalid { .. }));

    // A status item whose command is not registered.
    let unknown = Presentation::StatusItem(StatusItemDescriptor {
        id: "acme.views/s".into(),
        side: Side::Left,
        priority: 0,
        command: Some("acme.notRegistered".into()),
        text: StatusText::Capability("acme.items".into()),
        label: None,
        refresh_on: Vec::new(),
        tooltip: None,
        origin: acme(),
    });
    assert!(matches!(
        refused(unknown),
        PresentationError::Invalid { .. }
    ));

    // Duplicates of a built-in id, and a flood.
    let mut v = tree_view("explorer", "acme.items", Origin::BuiltIn);
    if let Presentation::View(d) = &mut v {
        d.content = ViewContent::BuiltIn;
    }
    assert!(matches!(refused(v), PresentationError::Duplicate { .. }));
    for i in 0..MAX_PER_ORIGIN {
        f.ide
            .register_presentation(tree_view(&format!("acme.views/v{i}"), "acme.items", acme()))
            .unwrap();
    }
    assert!(matches!(
        f.ide
            .register_presentation(tree_view("acme.views/one-more", "acme.items", acme())),
        Err(PresentationError::TooMany { .. })
    ));
}

#[test]
fn a_declarative_tree_is_lazy_paged_bounded_and_attributed() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide
        .register_presentation(tree_view("test.items", "acme.items", Origin::BuiltIn))
        .unwrap();
    // Registered but never asked: nothing runs.
    let before = CALLS.with(std::cell::Cell::get);
    for _ in 0..5 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(2));
    }
    assert_eq!(CALLS.with(std::cell::Cell::get), before);

    let ticket = f.ide.request_view_data("test.items", None).unwrap();
    let page = wait(&mut f.ide, "test.items", ticket).unwrap();
    assert_eq!(page.rows.len(), 2);
    assert_eq!(page.rows[0].children[0].label, "Child");
    assert_eq!(page.rows[0].cells, vec![Cell::Badge("3".into())]);
    assert_eq!(page.rows[1].actions.len(), 1);
    assert_eq!(page.next.as_deref(), Some("2"));
    assert_eq!(page.attribution, "built-in");
    assert!(!page.truncated);
    // The answered ticket is gone.
    assert!(matches!(
        f.ide.view_data("test.items", ticket),
        ViewData::Failed(_)
    ));

    let ticket = f.ide.request_view_data("test.items", Some("2")).unwrap();
    let page = wait(&mut f.ide, "test.items", ticket).unwrap();
    assert_eq!(page.rows[0].id, "c");

    // Built-in views have no data to ask for; unknown views neither.
    assert!(f.ide.request_view_data("explorer", None).is_err());
    assert!(f.ide.request_view_data("acme.views/none", None).is_err());
}

/// A contributed view's data is asked for as its contributor, never as the
/// person looking at it: an extension (which holds no grants yet) cannot
/// read through a view what the person could, whether the source is its
/// own query or one of Sorite's.
#[test]
fn a_contributed_view_gets_only_its_contributors_grants() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide
        .register_presentation(tree_view("acme.views/own", "acme.items", acme()))
        .unwrap();
    f.ide
        .register_presentation(tree_view(
            "acme.views/borrowed",
            "sorite.vcs_status",
            acme(),
        ))
        .unwrap();
    let before = CALLS.with(std::cell::Cell::get);
    for view in ["acme.views/own", "acme.views/borrowed"] {
        let refused = f.ide.request_view_data(view, None).unwrap_err();
        assert!(refused.contains("holds no grant"), "{view}: {refused}");
    }
    assert_eq!(
        CALLS.with(std::cell::Cell::get),
        before,
        "the handler never ran"
    );
    // The same query as the person (a first-party view) is answered, so
    // the refusal is the contributor's, not the query's.
    f.ide
        .register_presentation(tree_view("test.own", "acme.items", Origin::BuiltIn))
        .unwrap();
    let ticket = f.ide.request_view_data("test.own", None).unwrap();
    assert!(wait(&mut f.ide, "test.own", ticket).is_ok());
    // An adapter's entry runs as the adapter's extension.
    assert_eq!(
        ide_core::presentation::contributor_caller(
            &Origin::External {
                adapter: ide_contracts::QualifiedId::parse("acme.adapter/bridge").unwrap(),
                name: "bridge".into(),
            },
            |_| None
        ),
        Some(ide_contracts::Caller::Extension(
            ide_core::access::InstallId::new(
                ide_core::presentation::NOT_INSTALLED,
                ExtensionId::parse("acme.adapter").unwrap()
            )
        ))
    );
}

fn deep(depth: usize) -> Value {
    let mut row = json!({"id": "leaf", "label": "leaf"});
    for i in 0..depth {
        row = json!({"id": format!("d{i}"), "label": "x", "children": [row]});
    }
    row
}

#[test]
fn hostile_view_data_is_contained() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide
        .register_presentation(tree_view("test.items", "acme.items", Origin::BuiltIn))
        .unwrap();
    let mut ask = |content: String| {
        ANSWER.with(|a| *a.borrow_mut() = content);
        let ticket = f.ide.request_view_data("test.items", None).unwrap();
        let page = wait(&mut f.ide, "test.items", ticket);
        ANSWER.with(|a| a.borrow_mut().clear());
        page
    };

    // Too many rows, too deep, long and control-laden text, markup kept
    // as text, unknown and too many actions, bad icons, NaN.
    let many: Vec<Value> = (0..MAX_ROWS + 50)
        .map(|i| json!({"id": i.to_string(), "label": "r"}))
        .collect();
    let page = ask(json!({"rows": many}).to_string()).unwrap();
    assert_eq!(page.rows.len(), MAX_ROWS);
    assert!(page.truncated);

    let page = ask(json!({"rows": [deep(MAX_DEPTH + 4)]}).to_string()).unwrap();
    let mut depth = 1;
    let mut row: &TreeRow = &page.rows[0];
    while let Some(child) = row.children.first() {
        depth += 1;
        row = child;
    }
    assert_eq!(depth, MAX_DEPTH);
    assert!(page.truncated);

    let page = ask(
        json!({"rows": [{
            "id": "x",
            "label": format!("<img src=x onerror=alert(1)>\u{7}{}", "y".repeat(2 * MAX_TEXT)),
            "cells": [{"kind": "icon", "value": "javascript:alert(1)"}, {"kind": "text", "value": "<b>t</b>"}],
            "actions": [
                {"title": "Run", "command": "acme.notRegistered"},
                {"title": "Open", "command": "file.saveAll", "args": {"x": "y".repeat(5000)}}
            ]
        }]})
        .to_string(),
    )
    .unwrap();
    let r = &page.rows[0];
    assert_eq!(r.label.chars().count(), MAX_TEXT);
    assert!(
        r.label.starts_with("<img src=x onerror=alert(1)>y"),
        "kept as text"
    );
    assert_eq!(r.cells[0], Cell::Icon("unknown".into()));
    assert_eq!(r.cells[1], Cell::Text("<b>t</b>".into()));
    assert_eq!(r.actions.len(), 1);
    assert_eq!(r.actions[0].command, "file.saveAll");
    assert_eq!(r.actions[0].args, Value::Null);
    assert!(page.truncated);

    // Over the byte limit, or not a tree at all.
    let huge = json!({"rows": [{"id": "x", "label": "z".repeat(300 * 1024)}]}).to_string();
    assert!(ask(huge).unwrap_err().contains("larger"));
    assert!(ask("<html>".into()).unwrap_err().contains("not a tree"));
}

/// A view no frontend asks about holds a descriptor only; 100 synthetic
/// contributions start no work. (Heap size per contribution is measured
/// by `examples/presentation_memory.rs`, advisory.)
#[test]
fn many_contributions_cost_nothing_while_hidden() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    let before = CALLS.with(std::cell::Cell::get);
    for i in 0..MAX_PER_ORIGIN {
        f.ide
            .register_presentation(tree_view(&format!("acme.views/v{i}"), "acme.items", acme()))
            .unwrap();
    }
    for _ in 0..5 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(2));
    }
    assert_eq!(CALLS.with(std::cell::Cell::get), before);
    // 19 built-in views (Dependencies since Phase 3 028, Resources since
    // 030, Profiler since 031, HTTP Requests and Documentation since 034,
    // Pull and Merge Requests since 037), the TODO Explorer (P4E-035) and
    // the Regex Playground (P4E-009).
    assert_eq!(f.ide.presentation().views().len(), 22 + MAX_PER_ORIGIN);
}

fn status_item(id: &str, source: &str, origin: Origin) -> Presentation {
    Presentation::StatusItem(StatusItemDescriptor {
        id: id.into(),
        side: Side::Right,
        priority: 0,
        command: None,
        text: StatusText::Capability(source.into()),
        label: None,
        refresh_on: Vec::new(),
        tooltip: Some("Fallback".into()),
        origin,
    })
}

fn wait_status(
    ide: &mut Ide,
    item: &str,
    ticket: CallTicket,
) -> Result<(String, Option<String>), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match ide.status_text(item, ticket) {
            StatusData::Ready { text, tooltip } => return Ok((text, tooltip)),
            StatusData::Failed(why) => return Err(why),
            StatusData::Pending => {}
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "timed out");
    }
}

/// NF-R20: a status item's capability text is asked for lazily, as its
/// contributor, and arrives as bounded plain text.
#[test]
fn a_status_items_text_is_lazy_plain_and_bounded() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide
        .register_presentation(status_item("test.status", "acme.items", Origin::BuiltIn))
        .unwrap();
    let before = CALLS.with(std::cell::Cell::get);
    for _ in 0..5 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(2));
    }
    assert_eq!(
        CALLS.with(std::cell::Cell::get),
        before,
        "nothing runs unasked"
    );

    let mut ask = |content: String| {
        ANSWER.with(|a| *a.borrow_mut() = content);
        let ticket = f.ide.request_status_text("test.status").unwrap();
        let got = wait_status(&mut f.ide, "test.status", ticket);
        ANSWER.with(|a| a.borrow_mut().clear());
        // The answered ticket is gone.
        assert!(matches!(
            f.ide.status_text("test.status", ticket),
            StatusData::Failed(_)
        ));
        got
    };
    assert_eq!(
        ask(json!({"text": "3 ok", "tooltip": "All\u{7} fine"}).to_string()).unwrap(),
        ("3 ok".into(), Some("All fine".into()))
    );
    // No tooltip in the answer: the item's own.
    assert_eq!(
        ask(json!({"text": "<b>x</b>\n"}).to_string()).unwrap(),
        ("<b>x</b>".into(), Some("Fallback".into()))
    );
    assert_eq!(ask(json!("plain").to_string()).unwrap().0, "plain");
    assert_eq!(ask("not json".into()).unwrap().0, "not json");
    assert_eq!(
        ask(json!({"text": "y".repeat(3 * MAX_TEXT)}).to_string())
            .unwrap()
            .0
            .chars()
            .count(),
        MAX_TEXT
    );
    assert!(ask(json!({"tooltip": "no text"}).to_string()).is_err());
    assert!(ask(json!([1, 2]).to_string()).is_err());
    assert!(ask("z".repeat(64 * 1024)).is_err());

    // Built-in items are drawn by Sorite; unknown items do not exist.
    let builtin = f.ide.presentation().status_items()[0].id.clone();
    assert!(f.ide.request_status_text(&builtin).is_err());
    assert!(f.ide.request_status_text("acme.views/none").is_err());
}

/// A contributed status item runs as its contributor, which holds no
/// grants: refused before the handler runs.
#[test]
fn a_contributed_status_item_gets_only_its_contributors_grants() {
    let mut f = fixture();
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    f.ide
        .register_presentation(status_item("acme.views/s", "acme.items", acme()))
        .unwrap();
    let before = CALLS.with(std::cell::Cell::get);
    let refused = f.ide.request_status_text("acme.views/s").unwrap_err();
    assert!(refused.contains("holds no grant"), "{refused}");
    assert_eq!(CALLS.with(std::cell::Cell::get), before);
}

// ---- contributed tab types (AW-002, ADR 0080) -----------------------------------

fn start_describe(
    _: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    CALLS.with(|c| c.set(c.get() + 1));
    let args: Value = input.typed().unwrap_or(Value::Null);
    let instance = args["instance"].as_str().unwrap_or_default().to_owned();
    let content = match instance.as_str() {
        "broken" => "not json".to_owned(),
        _ => json!({
            "title": format!("Report {instance}\u{7}"),
            "icon": "list-tree",
            "dirty": instance == "edited",
            "closeReason": "the report is still being written",
        })
        .to_string(),
    };
    Ok(ToolStart::Done(ToolOutput {
        content,
        items: 1,
        ..ToolOutput::default()
    }))
}

fn tab_query(id: &str, start: ide_core::capabilities::StartFn) -> Capability {
    let mut c = tree_query(id);
    c.descriptor.input_schema = json!({"type": "object", "properties": {"instance": {"type": "string"}, "page": {"type": "string"}}, "required": ["instance"], "additionalProperties": false});
    c.handler = CapabilityHandler::Native(NativeCapability::Query {
        owner: "tests",
        validate: validate::tab,
        start,
    });
    c
}

fn report_tab(id: &str, confirm_close: bool) -> TabTypeDescriptor {
    TabTypeDescriptor {
        id: id.into(),
        title: "Report".into(),
        icon: Some("list-tree".into()),
        content: ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: "acme.report".into(),
        },
        instances: TabInstances::Many { max: 4 },
        describe: Some("acme.describe".into()),
        restore: true,
        confirm_close,
        origin: acme(),
    }
}

fn with_tab_queries(f: &mut Fixture) {
    f.ide
        .register_capability(tab_query("acme.describe", start_describe))
        .unwrap();
    f.ide
        .register_capability(tab_query("acme.report", start_tree))
        .unwrap();
}

fn wait_info(ide: &mut Ide, tab: &str, ticket: CallTicket) -> TabInfoData {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match ide.tab_info(tab, ticket) {
            TabInfoData::Pending => {}
            done => return done,
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "timed out");
    }
}

#[test]
fn tab_types_are_validated_like_views_and_share_their_namespace() {
    let mut f = fixture();
    with_tab_queries(&mut f);
    let mut refused = |t: TabTypeDescriptor| {
        f.ide
            .register_presentation(Presentation::TabType(t))
            .unwrap_err()
    };
    let base = report_tab("acme.views/report", false);
    for bad in [
        TabTypeDescriptor {
            content: ViewContent::Isolated,
            ..base.clone()
        },
        TabTypeDescriptor {
            content: ViewContent::BuiltIn,
            ..base.clone()
        },
        TabTypeDescriptor {
            instances: TabInstances::Many { max: 0 },
            ..base.clone()
        },
        TabTypeDescriptor {
            instances: TabInstances::Many { max: 33 },
            ..base.clone()
        },
        TabTypeDescriptor {
            describe: Some("acme.missing".into()),
            ..base.clone()
        },
        TabTypeDescriptor {
            content: ViewContent::Declarative {
                model: ViewModelKind::Tree,
                source: "acme.missing".into(),
            },
            ..base.clone()
        },
        TabTypeDescriptor {
            icon: Some("../x.svg".into()),
            ..base.clone()
        },
        TabTypeDescriptor {
            title: "Bell\u{7}".into(),
            ..base.clone()
        },
        // Not namespaced by its extension.
        TabTypeDescriptor {
            id: "report".into(),
            ..base.clone()
        },
    ] {
        assert!(matches!(refused(bad), PresentationError::Invalid { .. }));
    }
    f.ide
        .register_presentation(Presentation::TabType(base.clone()))
        .unwrap();
    assert_eq!(f.ide.presentation().tab_types().len(), 1);
    // One namespace with views.
    assert!(matches!(
        f.ide
            .register_presentation(tree_view("acme.views/report", "acme.report", acme())),
        Err(PresentationError::Duplicate { .. })
    ));
    // Only its origin removes it.
    assert!(
        f.ide
            .unregister_presentation("acme.views/report", &other())
            .is_err()
    );
    f.ide
        .unregister_presentation("acme.views/report", &acme())
        .unwrap();
    assert!(f.ide.presentation().tab_type("acme.views/report").is_none());
    // Bounded per origin, with views.
    for i in 0..MAX_PER_ORIGIN {
        f.ide
            .register_presentation(Presentation::TabType(report_tab(
                &format!("acme.views/t{i}"),
                false,
            )))
            .unwrap();
    }
    assert!(matches!(
        f.ide
            .register_presentation(Presentation::TabType(report_tab("acme.views/more", false))),
        Err(PresentationError::TooMany { .. })
    ));
}

#[test]
fn a_tab_instance_is_described_by_its_service_as_its_contributor() {
    let mut f = fixture();
    with_tab_queries(&mut f);
    // As its contributor: an extension holds no grants yet, so its tab
    // is refused before the handler runs; a first-party type is answered.
    f.ide
        .register_presentation(Presentation::TabType(report_tab("acme.views/report", true)))
        .unwrap();
    CALLS.with(|c| c.set(0));
    let refused = f
        .ide
        .request_tab_info("acme.views/report", "a")
        .unwrap_err();
    assert!(refused.contains("holds no grant"), "{refused}");
    assert_eq!(CALLS.with(std::cell::Cell::get), 0);
    let builtin = |id: &str, confirm: bool| TabTypeDescriptor {
        origin: Origin::BuiltIn,
        ..report_tab(id, confirm)
    };
    f.ide
        .register_presentation(Presentation::TabType(builtin("test.report", true)))
        .unwrap();
    let ticket = f.ide.request_tab_info("test.report", "edited").unwrap();
    let TabInfoData::Ready(info) = wait_info(&mut f.ide, "test.report", ticket) else {
        panic!("no description");
    };
    assert_eq!(info.title, "Report edited", "plain text");
    assert!(info.dirty);
    assert_eq!(info.icon.as_deref(), Some("list-tree"));
    assert_eq!(
        info.close_reason.as_deref(),
        Some("the report is still being written")
    );
    assert_eq!(CALLS.with(std::cell::Cell::get), 1);

    // A malformed answer fails with a reason; a bad token is refused
    // before anything is called.
    let ticket = f.ide.request_tab_info("test.report", "broken").unwrap();
    assert!(matches!(
        wait_info(&mut f.ide, "test.report", ticket),
        TabInfoData::Failed(_)
    ));
    assert!(
        f.ide
            .request_tab_info("test.report", &"x".repeat(129))
            .is_err()
    );
    assert!(f.ide.request_tab_info("test.report", "a\nb").is_err());
    assert!(f.ide.request_tab_info("acme.views/none", "a").is_err());

    // Without confirm_close the service's reason is dropped.
    f.ide
        .register_presentation(Presentation::TabType(builtin("test.quiet", false)))
        .unwrap();
    let ticket = f.ide.request_tab_info("test.quiet", "a").unwrap();
    let TabInfoData::Ready(info) = wait_info(&mut f.ide, "test.quiet", ticket) else {
        panic!("no description");
    };
    assert_eq!(info.close_reason, None);

    // A declarative tab's data arrives attributed, as a view's does.
    let ticket = f.ide.request_tab_data("test.report", "a", None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let page = loop {
        match f.ide.tab_data("test.report", ticket) {
            ViewData::Ready(page) => break page,
            ViewData::Failed(why) => panic!("{why}"),
            ViewData::Pending => {}
        }
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline);
    };
    assert_eq!(page.rows[0].label, "First");
    assert_eq!(page.attribution, "built-in");
}

#[test]
fn disabling_an_extension_removes_its_tab_types_and_views() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let ext = base.join("config/extensions/acme");
    fs::create_dir_all(&ext).unwrap();
    fs::write(
        ext.join("extension.toml"),
        "manifest_version = 4\nid = \"acme.views\"\nname = \"Acme\"\nversion = \"1.0.0\"\n\n[host]\napi = \"^0.1\"\n",
    )
    .unwrap();
    let mut f = Fixture {
        ide: Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config")))),
        _dir: dir,
    };
    assert!(f.ide.extensions().get("acme.views").is_some());
    with_tab_queries(&mut f);
    f.ide
        .register_presentation(Presentation::TabType(report_tab(
            "acme.views/report",
            false,
        )))
        .unwrap();
    f.ide
        .register_presentation(tree_view("acme.views/items", "acme.report", acme()))
        .unwrap();
    f.ide.take_invalidations();
    f.ide.set_extension_enabled("acme.views", false).unwrap();
    assert!(f.ide.presentation().tab_type("acme.views/report").is_none());
    assert!(f.ide.presentation().view("acme.views/items").is_none());
    assert!(
        f.ide
            .take_invalidations()
            .contains(&Invalidation::Registry {
                registry: RegistryKind::Presentation
            })
    );
    // Built-ins are untouched.
    assert!(f.ide.presentation().view("explorer").is_some());
}

// ---- view badges (AW-003, ADR 0080 decision 5) --------------------------------

thread_local! {
    static BADGE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn start_badge(
    _: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    Ok(ToolStart::Done(ToolOutput {
        content: BADGE.with(|b| b.borrow().clone()),
        items: 1,
        ..ToolOutput::default()
    }))
}

fn badge_of(ide: &mut Ide, view: &str) -> BadgeData {
    let ticket = match ide.request_view_badge(view) {
        Ok(t) => t,
        Err(why) => return BadgeData::Failed(why),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match ide.view_badge(ticket) {
            BadgeData::Pending => {}
            other => return other,
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "timed out");
    }
}

#[test]
fn a_badge_answer_is_a_bounded_count_and_level_never_reserved_chrome() {
    assert_eq!(
        badge_from_result(r#"{"count": 3, "level": "error"}"#),
        Ok(Some(ViewBadge {
            count: 3,
            level: BadgeLevel::Error
        }))
    );
    assert_eq!(
        badge_from_result(r#"{"count": 2}"#).unwrap().unwrap().level,
        BadgeLevel::Info
    );
    assert_eq!(
        badge_from_result(r#"{"count": 0, "level": "warning"}"#),
        Ok(None)
    );
    for level in RESERVED_BADGE_LEVELS {
        let why = badge_from_result(&format!(r#"{{"count": 1, "level": "{level}"}}"#)).unwrap_err();
        assert!(why.contains("reserved"), "{why}");
    }
    assert!(badge_from_result(r#"{"count": 1, "level": "blink"}"#).is_err());
    assert!(badge_from_result(r#"{"count": -1}"#).is_err());
    assert!(badge_from_result("[]").is_err());
    let big = format!(
        r#"{{"count": 1, "level": "info", "x": "{}"}}"#,
        "y".repeat(300)
    );
    assert!(badge_from_result(&big).is_err());
}

#[test]
fn a_view_badge_is_asked_as_its_contributor_and_problems_has_one() {
    let mut f = fixture();
    // Naming a query that is not registered is refused.
    let mut v = tree_view("test.badged", "acme.items", Origin::BuiltIn);
    if let Presentation::View(d) = &mut v {
        d.content = ViewContent::BuiltIn;
        d.badge = Some("test.badge".into());
    }
    let refused = f.ide.register_presentation(v.clone()).unwrap_err();
    assert!(refused.to_string().contains("badge"), "{refused}");
    let mut query = tree_query("test.badge");
    query.handler = CapabilityHandler::Native(NativeCapability::Query {
        owner: "tests",
        validate: validate::page,
        start: start_badge,
    });
    f.ide.register_capability(query).unwrap();
    f.ide.register_presentation(v).unwrap();

    BADGE.with(|b| *b.borrow_mut() = r#"{"count": 5, "level": "warning"}"#.into());
    assert_eq!(
        badge_of(&mut f.ide, "test.badged"),
        BadgeData::Ready(Some(ViewBadge {
            count: 5,
            level: BadgeLevel::Warning
        }))
    );
    BADGE.with(|b| *b.borrow_mut() = r#"{"count": 1, "level": "approval"}"#.into());
    assert!(matches!(
        badge_of(&mut f.ide, "test.badged"),
        BadgeData::Failed(why) if why.contains("reserved")
    ));

    // An extension's view asks as the extension, which holds no grant.
    f.ide.register_capability(tree_query("acme.items")).unwrap();
    let mut ext = tree_view("acme.views/counted", "acme.items", acme());
    if let Presentation::View(d) = &mut ext {
        d.badge = Some("test.badge".into());
    }
    f.ide.register_presentation(ext).unwrap();
    assert!(matches!(
        badge_of(&mut f.ide, "acme.views/counted"),
        BadgeData::Failed(why) if why.contains("holds no grant")
    ));
    // A view without a badge has nothing to ask.
    assert!(f.ide.request_view_badge("explorer").is_err());

    // Problems: errors and warnings; none here, so nothing is drawn.
    let problems = f.ide.presentation().view("problems").unwrap().clone();
    assert_eq!(problems.badge.as_deref(), Some("sorite.problem_counts"));
    assert_eq!(problems.refresh_on, ["diagnostics"]);
    assert_eq!(badge_of(&mut f.ide, "problems"), BadgeData::Ready(None));
}
